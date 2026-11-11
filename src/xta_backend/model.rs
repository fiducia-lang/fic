//! Fiducia → UPPAAL NTA transpilation.
//!
//! Three passes over `tast`, beside the Ccfg:
//! 1. data-layer constants → global declarations;
//! 2. channels → global declarations (async ones relayed by the
//!    `ChannelAutogen` template, a bidirectional one as two unidirectional
//!    ones);
//! 3. each PD → one template: its `Orchestration` (one graph per entry
//!    point) is printed by [`handler`]
//!    under the platform's two rules — `init` once, committed (MK-Init), then
//!    `notified`, its exit wired back to its head (MK-Restart). Interleaving
//!    between PDs is UPPAAL's parallel composition, as it is the glts's.
//!    Every `notified` location is urgent: the model does not count time, so
//!    no PD waits while it can move. Progress, not fairness. A `protected`
//!    graph is entered by a `Sync` channel's call, answers the waiting
//!    caller, and goes back to where the callee was (`call`).
//!
//! The model is a slight over-approximation of the application, not a
//! bisimulation of it: constructors run in any order rather than by
//! priority, and PDs interleave freely, without the scheduler's priorities
//! or run to completion. An invariant verified on it holds of the
//! application; a counterexample may be one the platform cannot produce.
//!
//! Translation scheme summary:
//! - A struct → a global `typedef struct { … } Name;` of the same fields,
//!   after the structs its fields are of; a variable's type is `bool`,
//!   the struct's name, or `int` (UPPAAL has no widths), an array's length
//!   on its declarator, and a local's default fills every field
//! - Unbuffered `Chan` → native UPPAAL `chan c;`; a `Sync` send is `c!`,
//!   its value, if any, in `c_val`, then a wait for the callee's `ret_<pd>?`
//! - Computation events → template-local functions; an edge firing the
//!   event carries update label `name()`
//! - Calls to contracted foreign functions (Viper or ACSL) → a declared
//!   UPPAAL function per function a PD calls, `ffi_<name>`: `requires` as
//!   `assert`s, never a guard, so the enabled edges are the Ccfg's;
//!   `ensures retval == E` as its `return`. `x = io.f(a)` becomes
//!   `x = ffi_f(a);`, a guard `[io.p(a)]` becomes `(ffi_p(a)) != (0)`, a
//!   discarded value is still a call. An uncontracted call stays opaque (a
//!   comment, or `0` in a guard).
//! - Ccfg edge → transition: the guard printed as is, the event as
//!   `(synchronisation, update)`; a silent edge is unlabelled and `hang`
//!   is an unlabelled self-loop

use std::collections::{BTreeSet, HashSet};

use crate::ast::{ChannelKind, IrqKind, PrimitiveType, ProtectionDomainDecl};
use crate::base::{BodyVarKind, ChanId, IdVec, PdId, ProcId, StructId, VarRef};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location as LocationId};
use crate::ccfg::system::{Orchestration, System};
use crate::ccfg::Ring;
use crate::foreign::calls::call_sites;
use crate::foreign::contract::ContractTable;
use crate::tast::{Channel, Comm, Event, Field as StructField, ProgramView, Tast, Ty, TyEnv};
use crate::ty::value::ConstValue;

use super::contract::{pancake_function, Contracts};
use super::xta::{
    ArrayDim, DeclId, Declarator, Expr, Field, FieldInit, GlobalDecl, Initializer, Instantiation,
    Location, LocationKind, Nta, ProcLocalDecl, Template, Transition, Type, TypeDef, TypeExpr,
    VarDecl, KEYWORDS,
};
use super::{call, irq, queue};

/// Transpile a typed Fiducia project and its graphs to a UPPAAL NTA.
///
/// `contracts` are declared as functions; an empty table leaves every
/// foreign call opaque. No I/O.
#[must_use]
pub fn transpile(tast: &Tast, ccfg: &System, contracts: &ContractTable) -> Nta {
    let tenv = &tast.tenv;
    let mut nta = Nta::default();
    let mut ch_template = transpile_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();

    // Pass 0: structs → global typedefs, a struct after the ones its
    // fields are of; then data-layer constants → global declarations,
    // folded to their values (guard expressions reference them by name).
    for id in struct_order(tenv) {
        nta.global_declarations.push(struct_typedef(tenv, id));
    }
    for c in tenv.consts.iter() {
        nta.global_declarations.push(const_decl(&c.name, &c.value));
    }
    nta.global_declarations
        .extend(queue::decls(tenv, &ccfg.rings));
    nta.global_declarations.extend(call::value_decls(tenv));
    nta.global_declarations.extend(call::return_decls(tenv));
    let irqs = irq::awaited(ccfg);
    nta.global_declarations.extend(irq::decls(&irqs));

    // Pass 1: channels → global declarations.
    for ch in tenv.chans.iter() {
        transpile_channel(&mut nta, tenv, ch, &mut ch_template);
    }

    // Pass 2: PDs → templates.
    for (id, pd) in tenv.pds.iter_enumerated() {
        let names = ProgramView::new(tast, id);
        let template = transpile_pd(pd, names, &ccfg.programs[id], contracts, &ccfg.rings);
        // Sanitize: avoid UPPAAL 5 reserved words as instance names.
        let instance = uppaal_safe_name(&pd.name);
        nta.instances.push(Instantiation {
            name: instance.clone(),
            params: Vec::new(),
            template: template.name.clone(),
            args: Vec::new(),
        });
        nta.system_processes.push(instance);
        nta.templates.push(template);
    }

    nta.system_processes.push(ch_instance);
    nta.templates.push(ch_template);
    if let Some(environment) = irq::environment(&irqs) {
        nta.instances.push(Instantiation {
            name: "environment".to_owned(),
            params: Vec::new(),
            template: environment.name.clone(),
            args: Vec::new(),
        });
        nta.system_processes.push("environment".to_owned());
        nta.templates.push(environment);
    }

    nta
}

/// Add the global declaration line(s) for one Fiducia channel.
fn transpile_channel(nta: &mut Nta, tenv: &TyEnv, ch: &Channel, ch_b: &mut Template) {
    if ch.buffer.is_some() {
        // Its queue is declared with the others (`queue::decls`).
        return;
    }
    match ch.kind {
        // Unbuffered and synchronous: a UPPAAL rendezvous.
        ChannelKind::SyncUni => nta.global_declarations.push(chan_decl(&ch.name)),
        ChannelKind::AsyncUni => relay(nta, &ch.name, ch_b),
        ChannelKind::AsyncBi => {
            relay(nta, &toward(tenv, ch, ch.receiver.pd), ch_b);
            relay(nta, &toward(tenv, ch, ch.sender.pd), ch_b);
        }
    }
}

/// The unidirectional half of async channel `ch` that delivers to `pd`: the
/// channel itself if it is unidirectional, `<c>_to_<pd>` if bidirectional.
fn toward(tenv: &TyEnv, ch: &Channel, pd: PdId) -> String {
    match ch.kind {
        ChannelKind::AsyncBi => format!("{}_to_{}", ch.name, tenv.pds[pd].name),
        _ => ch.name.clone(),
    }
}

/// One unidirectional async channel `half`, relayed by the channel template:
/// a send on `<h>_send` sets `<h>_rx`; while it is set, the relay offers
/// `<h>_recv` to the receiver and clears it.
fn relay(nta: &mut Nta, half: &str, ch_b: &mut Template) {
    let (offer, take, flag) = (
        format!("{half}_send"),
        format!("{half}_recv"),
        format!("{half}_rx"),
    );
    nta.global_declarations.push(chan_decl(&offer));
    nta.global_declarations.push(chan_decl(&take));
    ch_b.declarations.push(ProcLocalDecl::Var(VarDecl::single(
        TypeExpr::plain(Type::Bool),
        &flag,
        None,
    )));
    let id = &ch_b.init;
    ch_b.transitions.push(self_loop(
        id,
        None,
        format!("{offer}?"),
        format!("{flag} := 1"),
    ));
    ch_b.transitions.push(self_loop(
        id,
        Some(flag.clone()),
        format!("{take}!"),
        format!("{flag} := 0"),
    ));
}

/// A relay transition of the channel template.
fn self_loop(id: &str, guard: Option<String>, sync: String, update: String) -> Transition {
    Transition {
        source: id.to_owned(),
        target: id.to_owned(),
        select: None,
        guard,
        sync: Some(sync),
        update: Some(update),
    }
}

/// `const int N = 5;` — a folded data-layer constant.
fn const_decl(name: &str, value: &ConstValue) -> GlobalDecl {
    // The model's integers are UPPAAL's (`Expr::Int`); a fic value of any
    // width is one of them.
    let int = |n: i128| (Type::Int, Expr::Int(n));
    let (ty, init) = match *value {
        ConstValue::Int8(v) => int(v.into()),
        ConstValue::Int16(v) => int(v.into()),
        ConstValue::Int32(v) => int(v.into()),
        ConstValue::Int64(v) => int(v.into()),
        ConstValue::UInt8(v) => int(v.into()),
        ConstValue::UInt16(v) => int(v.into()),
        ConstValue::UInt32(v) => int(v.into()),
        ConstValue::UInt64(v) => int(v.into()),
        ConstValue::Bool(b) => (Type::Bool, Expr::Bool(b)),
    };
    GlobalDecl::Var(VarDecl::single(TypeExpr::constant(ty), name, Some(init)))
}

/// `chan <name>;` — a global channel declaration.
fn chan_decl(name: &str) -> GlobalDecl {
    GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Chan), name, None))
}

/// Transpile one Fiducia `ProtectionDomain` into a UPPAAL template: its
/// declarations, then its `Orchestration` printed by [`handler`]. `program`
/// is its program and that program's graphs, if it has processes.
fn transpile_pd(
    pd: &ProtectionDomainDecl,
    names: ProgramView<'_>,
    orchestration: &Orchestration,
    contracts: &ContractTable,
    rings: &IdVec<ChanId, Option<Ring>>,
) -> Template {
    let name = template_name(names.tenv, &pd.name);
    let mut declarations = Vec::new();
    let render = Contracts::new(contracts);

    // Locals, then process `x: T;` declarations hoisted for the guards to read;
    // the first declaration of a name wins.
    let body = names.body();
    let mut seen_vars: HashSet<&str> = HashSet::new();
    let hoisted = body.processes.iter().flat_map(|p| {
        p.body_vars
            .iter()
            .filter(|v| {
                matches!(
                    v.kind,
                    BodyVarKind::Decl | BodyVarKind::Binder { .. } | BodyVarKind::Param
                )
            })
            .map(|v| (&v.name, &v.ty))
    });
    let locals = names.locals().iter().map(|v| (&v.name, &v.ty));
    for (var, ty) in locals.chain(hoisted) {
        if seen_vars.insert(var) {
            let decl = var_decl(names, ty, var, true);
            declarations.push(ProcLocalDecl::Var(decl));
        }
    }

    // One declared function per contracted function this PD calls, before
    // the event functions that call them: `requires` become `assert`s, the
    // deterministic `ensures` becomes the `return`.
    let mut called = BTreeSet::new();
    for site in call_sites(names.body()) {
        called.insert(site.callee);
    }
    let mut declared: Vec<_> = called
        .into_iter()
        .filter_map(|f| contracts.contract(f))
        .collect();
    declared.sort_by(|a, b| a.name.cmp(&b.name));
    for contract in declared {
        declarations.push(ProcLocalDecl::Fn(pancake_function(contract)));
    }

    // Computation events as template-local functions, called from the
    // update labels `transpile_event` writes.
    for (id, _) in names.body().events.iter_enumerated() {
        declarations.push(ProcLocalDecl::Fn(render.event_function(names, id)));
    }

    // `protected` receives only at its head, on `Sync` channels.
    let buffered =
        queue::Buffered::of(names, [&orchestration.init, &orchestration.notified], rings);
    if !buffered.received.is_empty() {
        declarations.push(queue::awake_decl());
    }
    if orchestration.protected.is_some() {
        declarations.push(ProcLocalDecl::Var(VarDecl::single(
            TypeExpr::plain(Type::Int),
            call::FROM,
            Some(Expr::Int(0)),
        )));
    }
    let automaton = handler(&pd.name, orchestration, names, &render, &buffered);

    Template {
        name,
        params: Vec::new(),
        declarations,
        locations: automaton.locations,
        init: automaton.init,
        transitions: automaton.transitions,
    }
}

fn transpile_channel_template() -> Template {
    one_location(
        "ChannelAutogen".to_owned(),
        "InitChannel".to_owned(),
        Vec::new(),
    )
}

/// A template whose automaton is the single location `init`, named `Init`.
fn one_location(name: String, init: String, declarations: Vec<ProcLocalDecl>) -> Template {
    Template {
        name,
        params: Vec::new(),
        declarations,
        locations: vec![Location {
            id: init.clone(),
            name: "Init".to_string(),
            invariant: None,
            kind: LocationKind::Normal,
        }],
        init,
        transitions: Vec::new(),
    }
}

/// The location graph of one template.
struct Automaton {
    locations: Vec<Location>,
    init: String,
    transitions: Vec<Transition>,
}

/// Which entry-point graph a location belongs to — the tag keeps the two
/// graphs' numbering (both head `0`, exit `1`) apart in one template.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Graph {
    Init,
    Notified,
    Protected,
}

impl Graph {
    fn tag(self) -> &'static str {
        match self {
            Graph::Init => "init",
            Graph::Notified => "notified",
            Graph::Protected => "protected",
        }
    }
}

/// The two entry-point graphs under the platform's rules. MK-Init
/// (`Lean4CoreFi`'s `Boot`): `init` runs once — every location of its graph
/// is committed, so every constructor finishes before any notification —
/// and lands in `notified`'s head. MK-Restart (`GlobalState.invocation`):
/// an exit of `notified` ends the invocation, and the back-edge to its head
/// is the kernel re-invoking `notified`.
fn handler(
    pd: &str,
    orchestration: &Orchestration,
    names: ProgramView<'_>,
    contracts: &Contracts<'_>,
    buffered: &queue::Buffered,
) -> Automaton {
    let mut seen = HashSet::new();
    let mut automaton = Automaton {
        locations: Vec::new(),
        init: location_id(pd, Graph::Init, orchestration.init.init),
        transitions: Vec::new(),
    };
    let notified_head = location_id(pd, Graph::Notified, orchestration.notified.init);

    transpile_graph(
        pd,
        Graph::Init,
        &orchestration.init,
        (names, contracts, buffered),
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.init.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Init, *exit),
            notified_head.clone(),
        ));
    }

    transpile_graph(
        pd,
        Graph::Notified,
        &orchestration.notified,
        (names, contracts, buffered),
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.notified.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Notified, *exit),
            notified_head.clone(),
        ));
    }

    // `protected` (`call`): entered by a call at a resume point, its head
    // the answer, which goes back there; without one, the default answers.
    let points: Vec<String> = call::resume_points(&orchestration.notified)
        .into_iter()
        .map(|l| location_id(pd, Graph::Notified, l))
        .collect();
    let ret = call::ret(names.tenv, names.pd);
    if let Some(protected) = &orchestration.protected {
        transpile_graph(
            pd,
            Graph::Protected,
            protected,
            (names, contracts, buffered),
            &mut seen,
            &mut automaton,
        );
        let head = location_id(pd, Graph::Protected, protected.init);
        for exit in &protected.exits {
            automaton.transitions.push(silent(
                location_id(pd, Graph::Protected, *exit),
                head.clone(),
            ));
        }
        automaton
            .transitions
            .extend(call::calls(names, protected, &points, |l| {
                location_id(pd, Graph::Protected, l)
            }));
        automaton
            .transitions
            .extend(call::returns(&head, &ret, &points));
    } else {
        for (answer, transitions) in call::defaults(names, &ret, &points) {
            automaton.locations.push(Location {
                id: answer,
                name: fresh_name("answer", &mut seen),
                invariant: None,
                kind: LocationKind::Urgent,
            });
            automaton.transitions.extend(transitions);
        }
    }

    automaton
}

/// `base`, or `base_<n>` if a location of the template already has it.
fn fresh_name(base: &str, seen: &mut HashSet<String>) -> String {
    let mut name = base.to_owned();
    let mut n = 1;
    while seen.contains(&name) {
        n += 1;
        name = format!("{base}_{n}");
    }
    seen.insert(name.clone());
    name
}

/// One graph's locations (in id order) and edges into `out`; in the
/// notified graph, each location with a buffered arm can park and wake.
fn transpile_graph(
    pd: &str,
    graph: Graph,
    ccfg: &Ccfg,
    (names, contracts, buffered): (ProgramView<'_>, &Contracts<'_>, &queue::Buffered),
    seen: &mut HashSet<String>,
    out: &mut Automaton,
) {
    let mut ids: BTreeSet<LocationId> = BTreeSet::new();
    ids.insert(ccfg.init);
    ids.extend(ccfg.exits.iter().copied());
    for e in &ccfg.edges {
        ids.insert(e.src);
        ids.insert(e.target);
    }
    for &l in &ids {
        let raw = ccfg
            .names
            .get(&l)
            .map_or_else(|| format!("L{}", l.0), Clone::clone);
        out.locations.push(Location {
            id: location_id(pd, graph, l),
            name: location_name(graph, l, &raw, l == ccfg.init, seen),
            invariant: None,
            kind: if graph == Graph::Init {
                LocationKind::Committed
            } else {
                LocationKind::Urgent
            },
        });
    }
    for (i, e) in ccfg.edges.iter().enumerate() {
        // `protected`'s head receives are the calls (`call::calls`).
        if graph == Graph::Protected && e.src == ccfg.init {
            continue;
        }
        // A `Sync` send: the call, then a wait for the callee's return.
        if let Some(c) = call::send(names, contracts, e) {
            let wait = format!("{}_call{i}", location_id(pd, graph, e.src));
            out.locations.push(Location {
                id: wait.clone(),
                name: fresh_name(&format!("call_{}", c.chan), seen),
                invariant: None,
                kind: LocationKind::Urgent,
            });
            out.transitions.push(Transition {
                source: location_id(pd, graph, e.src),
                target: wait.clone(),
                select: None,
                guard: e
                    .guard
                    .as_ref()
                    .map(|g| contracts.guard(names, e.process, g)),
                sync: Some(format!("{}!", c.chan)),
                update: c.update,
            });
            out.transitions.push(Transition {
                source: wait,
                target: location_id(pd, graph, e.target),
                select: None,
                guard: None,
                sync: Some(format!("{}?", c.ret)),
                update: None,
            });
            continue;
        }
        out.transitions
            .extend(transpile_edge(pd, graph, e, (names, contracts, buffered)));
    }
    let received = &buffered.received;
    if graph == Graph::Notified && !received.is_empty() {
        for &l in &ids {
            let arms = queue::buffered_arms(names, ccfg, l);
            if !arms.is_empty() {
                let id = location_id(pd, graph, l);
                out.transitions
                    .extend(queue::park_and_wake(&id, &arms, names, contracts, received));
            }
        }
    }
}

fn location_id(pd: &str, graph: Graph, l: LocationId) -> String {
    format!("{pd}_{}_{}", graph.tag(), l.0)
}

/// The display name — what queries reference. The `notified` graph keeps
/// the Ccfg's names (`Notified`, `exit`, `L2`, a helper's name, `hang`);
/// the `init` graph prefixes its non-head names with `init_`. Names are
/// unique per template: a repeat gets its location number appended.
fn location_name(
    graph: Graph,
    l: LocationId,
    raw: &str,
    is_head: bool,
    seen: &mut HashSet<String>,
) -> String {
    let base = match graph {
        Graph::Init | Graph::Protected if !is_head => format!("{}_{raw}", graph.tag()),
        _ => uppaal_safe_location(raw),
    };
    let name = if seen.contains(&base) {
        format!("{base}_{}", l.0)
    } else {
        base
    };
    seen.insert(name.clone());
    name
}

/// One Ccfg edge as its transitions: guard via [`Contracts::guard`]; `hang`
/// and silent edges unlabelled. A buffered send is two, Send and Loss
/// ([`queue::send`]). In a PD that receives on a buffered channel, any other
/// receive or IRQ is a notification, so it wakes the PD.
fn transpile_edge(
    pd: &str,
    graph: Graph,
    edge: &Edge,
    (names, contracts, buffered): (ProgramView<'_>, &Contracts<'_>, &queue::Buffered),
) -> Vec<Transition> {
    let guard = edge
        .guard
        .as_ref()
        .map(|g| contracts.guard(names, edge.process, g));
    let at = |guard, sync, update| Transition {
        source: location_id(pd, graph, edge.src),
        target: location_id(pd, graph, edge.target),
        select: None,
        guard,
        sync,
        update,
    };
    if let Some(Label::Event(Event::Comm(comm))) = &edge.label {
        let (Comm::Send { chan, .. } | Comm::Recv { chan, .. }) = comm;
        let ch = names.chan(*chan);
        if ch.buffer.is_some() {
            return match comm {
                Comm::Send { expr, .. } => queue::send(
                    &ch.name,
                    guard,
                    expr.as_ref()
                        .map(|e| contracts.value(names, edge.process, e)),
                )
                .into_iter()
                .map(|(g, u)| at(Some(g), None, u))
                .collect(),
                Comm::Recv { binder, .. } => {
                    let binder = binder.map(|b| {
                        names.body().processes[edge.process].body_vars[b]
                            .name
                            .as_str()
                    });
                    let n = buffered.capacity.get(chan).copied().unwrap_or(0);
                    let (g, u) = queue::recv(&ch.name, guard, binder, n);
                    vec![at(Some(g), None, Some(u))]
                }
            };
        }
    }
    // A computation event whose ranged calls the edge chooses (`Choice`).
    if let Some(Label::Event(Event::Comp {
        event, carriers, ..
    })) = &edge.label
    {
        let choices = contracts.choices(names, *event);
        if !choices.is_empty() {
            let select = choices
                .iter()
                .map(|c| format!("{} : int[{}, {}]", c.name, c.range.0, c.range.1))
                .collect::<Vec<_>>()
                .join(", ");
            let ensures = choices
                .iter()
                .flat_map(|c| c.guard.iter().map(|g| format!("({g})")))
                .collect::<Vec<_>>()
                .join(" && ");
            let guard = Some(match guard {
                Some(g) => format!("({g}) && {ensures}"),
                None => ensures,
            });
            let args: Vec<&str> = carrier_args(names, edge.process, carriers)
                .into_iter()
                .chain(choices.iter().map(|c| c.name.as_str()))
                .collect();
            let call = format!(
                "{}({})",
                names.body().events[*event].sig.name,
                args.join(", ")
            );
            let mut t = at(guard, None, Some(call));
            t.select = Some(select);
            return vec![t];
        }
    }
    let (guard, sync, mut update) = match &edge.label {
        Some(Label::Event(Event::Irq {
            irq,
            kind: IrqKind::Await,
        })) => {
            let (g, u) = irq::take(*irq, guard);
            (Some(g), None, Some(u))
        }
        Some(Label::Event(Event::Irq {
            irq,
            kind: IrqKind::Ack,
        })) => (guard, None, Some(irq::ack(*irq))),
        None | Some(Label::Hang) => (guard, None, None),
        Some(Label::Event(event)) => {
            let (sync, update) = transpile_event(names, edge.process, event);
            (guard, sync, update)
        }
    };
    if edge.blocks() && !buffered.received.is_empty() {
        let wake = format!("{} = true", queue::AWAKE);
        update = Some(update.map_or(wake.clone(), |u| format!("{u}, {wake}")));
    }
    vec![at(guard, sync, update)]
}

fn silent(source: String, target: String) -> Transition {
    Transition {
        source,
        target,
        ..Transition::default()
    }
}

/// Transpile one event use-site to its UPPAAL transition labels:
/// `(synchronisation, update)`.
fn transpile_event(
    names: ProgramView<'_>,
    process: ProcId,
    event: &Event,
) -> (Option<String>, Option<String>) {
    match event {
        Event::Comm(comm @ (Comm::Send { chan, .. } | Comm::Recv { chan, .. })) => {
            let ch = names.chan(*chan);
            let send = matches!(comm, Comm::Send { .. });
            // A send goes on the half toward the other end, a receive on the
            // half toward this one.
            let other = if ch.sender.pd == names.pd {
                ch.receiver.pd
            } else {
                ch.sender.pd
            };
            let sync = match (ch.kind, send) {
                (ChannelKind::SyncUni, true) => format!("{}!", ch.name),
                (ChannelKind::SyncUni, false) => format!("{}?", ch.name),
                (_, true) => format!("{}_send!", toward(names.tenv, ch, other)),
                (_, false) => format!("{}_recv?", toward(names.tenv, ch, names.pd)),
            };
            (Some(sync), None)
        }
        Event::Comp {
            event, carriers, ..
        } => {
            // The event's template-local function, its carriers as its
            // arguments; an update label is an expression, so no `;`.
            let args = carrier_args(names, process, carriers).join(", ");
            (
                None,
                Some(format!("{}({args})", names.body().events[*event].sig.name)),
            )
        }
        Event::Irq { .. } => {
            // IRQ events are not modelled: the edge is unlabelled.
            (None, None)
        }
    }
}

/// The variables an event use passes as its carriers, by name in the
/// using process.
fn carrier_args<'a>(names: ProgramView<'a>, process: ProcId, carriers: &[VarRef]) -> Vec<&'a str> {
    let body_vars = &names.body().processes[process].body_vars;
    carriers
        .iter()
        .map(|v| names.var_in(body_vars, *v))
        .collect()
}

/// One Fiducia variable as a UPPAAL declaration. A template-local scalar
/// is `initialised` to its default (`int x = 0;`); an array (`int buf[16];`)
/// and a block-local declaration are not.
pub(super) fn var_decl(names: ProgramView<'_>, ty: &Ty, name: &str, initialised: bool) -> VarDecl {
    let array = array_dims(names.tenv, ty);
    let init = if initialised && array.is_empty() {
        Some(uppaal_default(names.tenv, ty))
    } else {
        None
    };
    VarDecl {
        ty: TypeExpr::plain(uppaal_type(names.tenv, ty)),
        ids: vec![DeclId {
            decl: Declarator {
                name: name.to_owned(),
                array,
            },
            init,
        }],
    }
}

/// The UPPAAL scalar type of a Fiducia type: `bool`, a struct's typedef,
/// else `int` — UPPAAL has no widths. An array's dimension belongs to the
/// declarator (`array_dims`), so its element type is the scalar here.
pub(super) fn uppaal_type(tenv: &TyEnv, t: &Ty) -> Type {
    match t {
        Ty::Prim(PrimitiveType::Bool) => Type::Bool,
        Ty::Prim(_) | Ty::Addr(_) => Type::Int,
        Ty::Struct(id) => Type::Named(typedef_name(tenv, *id)),
        Ty::Array { elem, .. } => uppaal_type(tenv, elem),
    }
}

/// A struct's typedef name: its own, `_t` appended when that is one of
/// UTAP's keywords.
fn typedef_name(tenv: &TyEnv, id: StructId) -> String {
    let name = &tenv.structs[id].name;
    if KEYWORDS.contains(&name.as_str()) {
        format!("{name}_t")
    } else {
        name.clone()
    }
}

/// `typedef struct { … } Name;` for one Fiducia struct, a field per field.
/// The fields of struct `id` the model keeps: not an array, whose contents a
/// program cannot index, so they never reach a guard; a frame's bytes stay
/// in the C.
fn modelled_fields(tenv: &TyEnv, id: StructId) -> impl Iterator<Item = &StructField> {
    tenv.structs[id]
        .fields
        .iter()
        .filter(|f| !matches!(f.ty, Ty::Array { .. }))
}

fn struct_typedef(tenv: &TyEnv, id: StructId) -> GlobalDecl {
    let fields = modelled_fields(tenv, id)
        .map(|f| Field {
            ty: TypeExpr::plain(uppaal_type(tenv, &f.ty)),
            ids: vec![Declarator {
                name: f.name.clone(),
                array: array_dims(tenv, &f.ty),
            }],
        })
        .collect();
    GlobalDecl::Type(TypeDef {
        ty: TypeExpr::plain(Type::Struct(fields)),
        ids: vec![Declarator::scalar(typedef_name(tenv, id))],
    })
}

/// The structs in an order UPPAAL declares them in: each after the structs
/// its fields are of, else in declaration order. Layouts are acyclic, so
/// the walk ends.
fn struct_order(tenv: &TyEnv) -> Vec<StructId> {
    fn visit(tenv: &TyEnv, id: StructId, done: &mut Vec<StructId>) {
        if done.contains(&id) {
            return;
        }
        for f in &tenv.structs[id].fields {
            if let Some(dep) = struct_of(&f.ty) {
                visit(tenv, dep, done);
            }
        }
        done.push(id);
    }
    let mut done = Vec::with_capacity(tenv.structs.len());
    for (id, _) in tenv.structs.iter_enumerated() {
        visit(tenv, id, &mut done);
    }
    done
}

/// The struct a type is, or is an array of.
fn struct_of(t: &Ty) -> Option<StructId> {
    match t {
        Ty::Struct(id) => Some(*id),
        Ty::Array { elem, .. } => struct_of(elem),
        Ty::Prim(_) | Ty::Addr(_) => None,
    }
}

/// The declarator's array dimensions, empty for a scalar: the length as
/// written, a const by its name. `byte buf[16]` in Fiducia becomes
/// `int buf[16];` in UPPAAL.
fn array_dims(tenv: &TyEnv, t: &Ty) -> Vec<ArrayDim> {
    match t {
        Ty::Array { len, .. } => vec![ArrayDim::Size(match len.written {
            Some(c) => Expr::ident(&tenv.consts[c].name),
            None => Expr::Int(i128::from(len.len)),
        })],
        _ => Vec::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; a struct → a brace
/// list of its fields' defaults, in order; an array → a brace list of its
/// length; everything else → `0`.
fn uppaal_default(tenv: &TyEnv, t: &Ty) -> Initializer {
    let list = |values: Vec<Initializer>| {
        Initializer::List(
            values
                .into_iter()
                .map(|value| FieldInit { name: None, value })
                .collect(),
        )
    };
    match t {
        Ty::Prim(PrimitiveType::Bool) => Initializer::Expr(Expr::Bool(false)),
        Ty::Prim(_) | Ty::Addr(_) => Initializer::Expr(Expr::Int(0)),
        Ty::Struct(id) => list(
            modelled_fields(tenv, *id)
                .map(|f| uppaal_default(tenv, &f.ty))
                .collect(),
        ),
        Ty::Array { elem, len } => {
            let n = usize::try_from(len.len).unwrap_or_default();
            list(vec![uppaal_default(tenv, elem); n])
        }
    }
}

/// A PD's template name: `UpperCamelCase`, `Pd` appended when a struct's
/// typedef has that name (PD `slot`, struct `Slot`), as the two share
/// UPPAAL's global scope.
fn template_name(tenv: &TyEnv, pd_name: &str) -> String {
    let name = upper_camel(pd_name);
    let taken = tenv
        .structs
        .iter_enumerated()
        .any(|(id, _)| typedef_name(tenv, id) == name);
    if taken {
        format!("{name}Pd")
    } else {
        name
    }
}

/// A UPPAAL-safe instance name for a PD: `_pd` appended when the raw name
/// is one of UTAP's keywords (`simulate`, `system`, …).
fn uppaal_safe_name(pd_name: &str) -> String {
    if KEYWORDS.contains(&pd_name) {
        format!("{pd_name}_pd")
    } else {
        pd_name.to_owned()
    }
}

/// A UPPAAL-safe location name: `proc init`'s head would otherwise be the
/// keyword `init`, and the Ccfg's exit the keyword `exit`.
fn uppaal_safe_location(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        upper_camel(name)
    } else {
        name.to_owned()
    }
}

/// Map a `snake_case` identifier to `UpperCamelCase` for a UPPAAL
/// template name (e.g. `eth_outer` → `EthOuter`, `phil0` → `Phil0`).
fn upper_camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    for segment in snake.split('_') {
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    use super::{handler, queue, upper_camel, Automaton, Contracts};

    use crate::base::{EventId, Idx, PdId};
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::tast::env::built;
    use crate::tast::ProgramView;
    use crate::xta_backend::xta::{LocationKind, Transition};

    const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

    /// The `pd` template's automaton for one program.
    fn automaton(fi: &str) -> Automaton {
        let (tast, _) = built(FIS, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let ccfg = build_ccfg(&tast).expect("builds the ccfg");
        let orchestration = &ccfg.programs[PdId::new(0)];
        let no_contracts = ContractTable::default();
        let contracts = Contracts::new(&no_contracts);
        let none = queue::Buffered {
            received: BTreeSet::new(),
            capacity: BTreeMap::new(),
        };
        handler("pd", orchestration, names, &contracts, &none)
    }

    fn is_silent(t: &Transition) -> bool {
        t.guard.is_none() && t.sync.is_none() && t.update.is_none()
    }

    fn edges<'a>(a: &'a Automaton, source: &str, target: &str) -> Vec<&'a Transition> {
        a.transitions
            .iter()
            .filter(|t| t.source == source && t.target == target)
            .collect()
    }

    const LOOP: &str = "
        x: int;
        evt a: x = x + 1;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { a -> Skip; }
    ";

    #[test]
    fn init_exit_joins_notified_head() {
        let a = automaton(LOOP);
        assert_eq!(a.init, "pd_init_0");
        let join = edges(&a, "pd_init_1", "pd_notified_0");
        assert_eq!(join.len(), 1);
        assert!(is_silent(join[0]));
    }

    #[test]
    fn notified_exit_loops_to_head() {
        let a = automaton(LOOP);
        let fired = edges(&a, "pd_notified_0", "pd_notified_1");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].update.as_deref(), Some("a()"));
        let back = edges(&a, "pd_notified_1", "pd_notified_0");
        assert_eq!(back.len(), 1);
        assert!(is_silent(back[0]));
    }

    /// A reference to the entry process is a back-edge to its head, with
    /// no pass through the exit.
    #[test]
    fn notified_self_reference_loops_to_head() {
        let a = automaton(&LOOP.replace("a -> Skip;", "a -> Notified();"));
        let fired = edges(&a, "pd_notified_0", "pd_notified_0");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].update.as_deref(), Some("a()"));
        assert!(edges(&a, "pd_notified_0", "pd_notified_1").is_empty());
    }

    #[test]
    fn init_locations_are_committed_notified_are_urgent() {
        let a = automaton(LOOP);
        for l in &a.locations {
            let kind = if l.id.starts_with("pd_init_") {
                LocationKind::Committed
            } else {
                LocationKind::Urgent
            };
            assert_eq!(l.kind, kind, "{}", l.id);
        }
    }

    #[test]
    fn init_and_notified_locations_do_not_collide() {
        let a = automaton(LOOP);
        let ids: HashSet<&str> = a.locations.iter().map(|l| l.id.as_str()).collect();
        let names: HashSet<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(ids.len(), a.locations.len());
        assert_eq!(names.len(), a.locations.len());
        for expected in ["Init", "init_exit", "Notified", "Exit"] {
            assert!(names.contains(expected), "missing {expected}: {names:?}");
        }
    }

    #[test]
    fn div_is_an_unlabelled_self_loop_on_hang() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Div; }
            ",
        );
        let hang = a
            .locations
            .iter()
            .find(|l| l.name == "hang")
            .expect("a hang location");
        let self_loop = edges(&a, &hang.id, &hang.id);
        assert_eq!(self_loop.len(), 1);
        assert!(is_silent(self_loop[0]));
        let into = a
            .transitions
            .iter()
            .filter(|t| t.target == hang.id && t.source != hang.id)
            .collect::<Vec<_>>();
        assert_eq!(into.len(), 1);
        assert!(is_silent(into[0]));
    }

    #[test]
    fn default_guard_keeps_lean_shape() {
        let a = automaton(
            "
            rounds: int;
            evt tally: rounds = rounds + 1;
            @bind(microkit.init)
            proc Init() { ball! -> Skip; }
            @bind(microkit.notified)
            proc Notified() {
                ball? -> tally -> Skip;
                [rounds < ROUNDS] ball! -> Notified()
             default Skip;
            }
            ",
        );
        // The guarded send loops to the head; the default ends at the exit.
        let serve = a
            .transitions
            .iter()
            .find(|t| t.target == "pd_notified_0" && t.sync.is_some())
            .expect("the guarded send");
        assert_eq!(serve.guard.as_deref(), Some("(rounds) < (ROUNDS)"));
        assert_eq!(serve.sync.as_deref(), Some("ball_to_peer_send!"));
        let to_exit: Vec<_> = a
            .transitions
            .iter()
            .filter(|t| t.target == "pd_notified_1")
            .collect();
        assert_eq!(to_exit.len(), 1, "{to_exit:?}");
        let fallthrough = to_exit[0];
        assert_eq!(
            fallthrough.guard.as_deref(),
            Some("!((((rounds) < (ROUNDS)) && (true)) || (false))")
        );
        assert!(fallthrough.update.is_none());
    }

    #[test]
    fn guarded_skip_is_a_guarded_silent_edge() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Skip; [x == 1] Skip; }
            ",
        );
        let to_exit = edges(&a, "pd_notified_2", "pd_notified_1");
        assert_eq!(to_exit.len(), 1);
        assert_eq!(to_exit[0].guard.as_deref(), Some("(x) == (1)"));
        assert!(to_exit[0].sync.is_none() && to_exit[0].update.is_none());
    }

    #[test]
    fn repeated_helper_names_are_disambiguated() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            evt b: x = 2;
            evt s: x = 3;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Step(); b -> Step(); }
            proc Step() { s -> Skip; }
            ",
        );
        let names: Vec<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
        let unique: HashSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        assert!(names.contains(&"Step"), "{names:?}");
        assert_eq!(
            names.iter().filter(|n| n.starts_with("Step_")).count(),
            1,
            "{names:?}"
        );
    }

    #[test]
    fn upper_camel_single_segment() {
        assert_eq!(upper_camel("phil0"), "Phil0");
    }

    #[test]
    fn upper_camel_multi_segment() {
        assert_eq!(upper_camel("eth_outer"), "EthOuter");
        assert_eq!(upper_camel("eth_outer_foo"), "EthOuterFoo");
    }

    #[test]
    fn upper_camel_empty() {
        assert_eq!(upper_camel(""), "");
    }

    #[test]
    fn a_mapping_vaddr_is_its_laid_out_address() {
        let fis = "MemoryRegion mr(0x1000);\nProtectionDomain pd(100);";
        let fi = "Mapping m(mr, \"rw\");\n\
                  x: Address;\n\
                  evt a: x = m.vaddr;";
        let (tast, _) = built(fis, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let no_contracts = ContractTable::default();
        let contracts = Contracts::new(&no_contracts);
        let body = contracts.event_function(names, EventId::new(0)).to_string();
        let vaddr = tast.tenv.mappings.iter().next().expect("one mapping").vaddr;
        assert!(body.contains(&format!("x = {vaddr};")), "{body}");
        assert!(!body.contains(".vaddr"), "{body}");
    }

    #[test]
    fn a_mapping_paddr_is_opaque_to_the_model() {
        let fis = "MemoryRegion mr(0x1000);\nProtectionDomain pd(100);";
        let fi = "Mapping m(mr, \"rw\");\n\
                  x: Address;\n\
                  evt a: x = m.paddr;";
        let (tast, _) = built(fis, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let no_contracts = ContractTable::default();
        let contracts = Contracts::new(&no_contracts);
        let body = contracts.event_function(names, EventId::new(0)).to_string();
        assert!(body.contains("x = /* m.paddr */ 0;"), "{body}");
    }
}
