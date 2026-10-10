//! Fiducia → UPPAAL NTA lowering.
//!
//! Three passes over the symbol table:
//! 1. data-layer constants → global declarations;
//! 2. channels → global declarations (async ones relayed by the
//!    `ChannelAutogen` template);
//! 3. each PD → one template: `fir::flatten_pd` gives the PD's
//!    `Orchestration` (one `Ccfg` per entry point) and [`handler`] prints it
//!    under the platform's two rules — `init` once, committed (MK-Init), then
//!    `notified`, its exit wired back to its head (MK-Restart). Interleaving
//!    between PDs is UPPAAL's parallel composition, as it is the glts's.
//!
//! The model is a slight over-approximation of the application, not a
//! bisimulation of it: constructors run in any order rather than by
//! priority, and PDs interleave freely, without the scheduler's priorities
//! or run to completion (#217). An invariant verified on it holds of the
//! application; a counterexample may be one the platform cannot produce.
//!
//! Translation scheme summary:
//! - Unbuffered `Chan` → native UPPAAL `chan c;`
//! - Computation events → template-local functions; an edge firing the
//!   event carries update label `ev()`
//! - Calls to contracted imports → a call to a declared UPPAAL function,
//!   one per contracted export (Pancake's Viper, C's ACSL): `requires` become
//!   `assert`s inside it, `ensures retval == E` becomes its `return`. `x =
//!   io.f(a)` becomes `x = io_f(a);`, a guard `[io.p(a)]` becomes
//!   `(io_p(a)) != (0)`, and a discarded-value call becomes a real call too
//!   (for its `assert`s). `requires` is not a guard: that would change
//!   which edges are enabled, desynchronising the XTA from the Ccfg it
//!   mirrors; an `assert` inside the call leaves enabledness untouched and
//!   only aborts `verifyta` if a reachable call violates it. A call into a
//!   C import is the same once Frama-C has read its ACSL; a foreign call
//!   with no contract at all stays opaque (a comment, or `0` in a guard).
//! - Ccfg edge → transition: the guard printed as is, the event as
//!   `(synchronisation, update)`; a silent edge is unlabelled and `hang`
//!   is an unlabelled self-loop

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;

use crate::ast::{
    ArraySize, ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, PrimitiveType, ProcessDecl,
    Program, ProtectionDomainDecl, Type as AstType, VarDecl as AstVarDecl,
};
use crate::eval::fold::ConstValue;
use crate::fir::{flatten_pd, Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::foreign::contract::ContractTable;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::{Namespace, ProgramScope, SymbolTable};

use super::contract::{pancake_function, Contracts};
use super::xta::{
    ArrayDim, DeclId, Declarator, Expr, GlobalDecl, Initializer, Instantiation, Location,
    LocationKind, Nta, ProcLocalDecl, Template, Transition, Type, TypeExpr, VarDecl, KEYWORDS,
};

/// Lower a validated Fiducia project to a UPPAAL NTA.
///
/// # Errors
///
/// If a protection domain with a program does not bind both mandatory
/// Microkit entry points (`microkit.init`, `microkit.notified`) — the same
/// conformance the C backend enforces.
///
/// `contracts` supplies the contracts declared as functions for calls into
/// Pancake imports; pass an empty table for a project without them.
pub fn lower(table: &SymbolTable<'_>, env: &ConstEnv, contracts: &ContractTable) -> Result<Nta> {
    let system = table.system();
    let mut nta = Nta::default();
    let mut ch_template = lower_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();

    // Pass 0: data-layer constants → global declarations, folded to
    // their values (guard expressions reference them by name).
    for c in system.consts.iter() {
        if let Some(value) = env.const_values.get(&c.name) {
            nta.global_declarations.push(const_decl(&c.name, value));
        }
    }

    // Pass 1: channels → global declarations.
    for ch in system.chans.iter() {
        lower_channel(&mut nta, ch, &mut ch_template);
    }

    // Pass 2: PDs → templates.
    for pd in system.pds.iter() {
        let program = table.program(&pd.name).map(ProgramScope::ast);
        let template = lower_pd(pd, program, &system.chans, contracts)?;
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

    Ok(nta)
}

/// Add the global declaration line(s) for one Fiducia channel.
fn lower_channel(nta: &mut Nta, ch: &ChannelDecl, ch_b: &mut Template) {
    if ch.buffer.is_some() {
        // Buffered channels (Async ... via N) need a counter encoding; the
        // capacity is not yet surfaced through the AST in a form usable
        // here. The comment keeps the omission visible in the model.
        nta.global_declarations.push(GlobalDecl::Comment(format!(
            "TODO: buffered chan `{}` not yet translated",
            ch.name
        )));
        return;
    }
    match ch.kind {
        // Unbuffered and synchronous: a UPPAAL rendezvous.
        ChannelKind::SyncUni => nta.global_declarations.push(chan_decl(&ch.name)),
        // Asynchronous: relayed by the `ChannelAutogen` template. A send on
        // `<c>_c` sets `<c>_c_rx`; while it is set, the relay offers
        // `c_<c>` to the receiver and clears it.
        ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
            let (offer, take, flag) = (
                format!("{}_c", ch.name),
                format!("c_{}", ch.name),
                format!("{}_c_rx", ch.name),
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
    }
}

/// A relay transition of the channel template.
fn self_loop(id: &str, guard: Option<String>, sync: String, update: String) -> Transition {
    Transition {
        source: id.to_owned(),
        target: id.to_owned(),
        guard,
        sync: Some(sync),
        update: Some(update),
    }
}

/// `const int N = 5;` — a folded data-layer constant.
fn const_decl(name: &str, value: &ConstValue) -> GlobalDecl {
    let (ty, init) = match *value {
        ConstValue::Int(v) => (Type::Int, Expr::Int(i128::from(v))),
        ConstValue::Bool(b) => (Type::Bool, Expr::Bool(b)),
    };
    GlobalDecl::Var(VarDecl::single(TypeExpr::constant(ty), name, Some(init)))
}

/// `chan <name>;` — a global channel declaration.
fn chan_decl(name: &str) -> GlobalDecl {
    GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Chan), name, None))
}

/// Lower one Fiducia `ProtectionDomain` into a UPPAAL template: its
/// declarations, then its `Orchestration` printed by [`handler`].
fn lower_pd(
    pd: &ProtectionDomainDecl,
    program: Option<&Program>,
    channels: &Namespace<'_, ChannelDecl>,
    contracts: &ContractTable,
) -> Result<Template> {
    let name = upper_camel(&pd.name);
    let mut declarations = Vec::new();
    let render = Contracts {
        pd: &pd.name,
        contracts,
    };

    let (processes, vars, events): (&[ProcessDecl], &[AstVarDecl], &[EvtDecl]) = match program {
        Some(p) => (&p.processes, &p.vars, &p.events),
        None => (&[], &[], &[]),
    };

    // Top-level vars become template-local declarations.
    // Process-body Decl nodes (e.g. `rx1: bool;` inside a proc) are also
    // hoisted here — they have no control-flow impact but are referenced
    // by guard expressions on transitions.
    let mut seen_vars: HashSet<&str> = HashSet::new();
    for v in vars {
        if seen_vars.insert(v.var_name.as_str()) {
            declarations.push(ProcLocalDecl::Var(var_decl(v, true)));
        }
    }
    for proc in processes {
        for v in proc.body.decls() {
            if seen_vars.insert(v.var_name.as_str()) {
                declarations.push(ProcLocalDecl::Var(var_decl(v, true)));
            }
        }
    }

    // One declared function per Pancake export this PD calls, before the
    // event functions that call them: `requires` become `assert`s, the
    // deterministic `ensures` becomes the `return`.
    for (alias, contract) in contracts.functions(&pd.name) {
        declarations.push(ProcLocalDecl::Fn(pancake_function(alias, contract)));
    }

    // Computation events become template-local functions; transitions
    // that fire the event carry update label `name();` (see
    // `lower_event`). Body statements translate per `Contracts::stmt`,
    // which calls the declared Pancake functions above.
    for ev in events {
        declarations.push(ProcLocalDecl::Fn(render.event_function(ev)));
    }

    // A PD with no processes (declared in the `.fis` without a `.fi`, or a
    // pure-mapping PD) has no entry points — emit a stub `Init` location so
    // the template still loads, and stop.
    if processes.is_empty() {
        return Ok(one_location(
            name,
            format!("{}_init", pd.name),
            declarations,
        ));
    }

    let prog = program.expect("non-empty processes imply a program");
    let orchestration = flatten_pd(&pd.name, prog)?;
    let automaton = handler(&pd.name, &orchestration, channels, &render);

    Ok(Template {
        name,
        params: Vec::new(),
        declarations,
        locations: automaton.locations,
        init: automaton.init,
        transitions: automaton.transitions,
    })
}

fn lower_channel_template() -> Template {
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
}

impl Graph {
    fn tag(self) -> &'static str {
        match self {
            Graph::Init => "init",
            Graph::Notified => "notified",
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
    channels: &Namespace<'_, ChannelDecl>,
    contracts: &Contracts<'_>,
) -> Automaton {
    let mut seen = HashSet::new();
    let mut automaton = Automaton {
        locations: Vec::new(),
        init: location_id(pd, Graph::Init, orchestration.init.init),
        transitions: Vec::new(),
    };
    let notified_head = location_id(pd, Graph::Notified, orchestration.notified.init);

    lower_graph(
        pd,
        Graph::Init,
        &orchestration.init,
        channels,
        contracts,
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.init.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Init, *exit),
            notified_head.clone(),
        ));
    }

    lower_graph(
        pd,
        Graph::Notified,
        &orchestration.notified,
        channels,
        contracts,
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.notified.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Notified, *exit),
            notified_head.clone(),
        ));
    }

    automaton
}

/// One graph's locations (in id order) and edges into `out`.
fn lower_graph(
    pd: &str,
    graph: Graph,
    ccfg: &Ccfg,
    channels: &Namespace<'_, ChannelDecl>,
    contracts: &Contracts<'_>,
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
    for l in ids {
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
                LocationKind::Normal
            },
        });
    }
    for e in &ccfg.edges {
        out.transitions
            .push(lower_edge(pd, graph, e, channels, contracts));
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
    let base = if !is_head && graph == Graph::Init {
        format!("init_{raw}")
    } else {
        uppaal_safe_location(raw)
    };
    let name = if seen.contains(&base) {
        format!("{base}_{}", l.0)
    } else {
        base
    };
    seen.insert(name.clone());
    name
}

/// One Ccfg edge as a transition: guard via [`Contracts::guard`]; `hang`
/// and silent edges unlabelled.
fn lower_edge(
    pd: &str,
    graph: Graph,
    edge: &Edge,
    channels: &Namespace<'_, ChannelDecl>,
    contracts: &Contracts<'_>,
) -> Transition {
    let (sync, update) = match &edge.evt {
        None => (None, None),
        Some(Event::CPEvent { name, .. }) if name == HANG => (None, None),
        Some(evt) => lower_event(evt, channels),
    };
    Transition {
        source: location_id(pd, graph, edge.src),
        target: location_id(pd, graph, edge.target),
        guard: edge.guard.as_ref().map(|g| contracts.guard(g)),
        sync,
        update,
    }
}

fn silent(source: String, target: String) -> Transition {
    Transition {
        source,
        target,
        ..Transition::default()
    }
}

/// Lower one event use-site to its UPPAAL transition labels:
/// `(synchronisation, update)`.
fn lower_event(
    event: &Event,
    channels: &Namespace<'_, ChannelDecl>,
) -> (Option<String>, Option<String>) {
    match event {
        Event::CMEvent { channel, kind, .. } => {
            let ch: &ChannelDecl = channels.get(channel).expect("Unknown channel type");
            // An async channel is relayed by the `ChannelAutogen` template:
            // the sender offers on `<c>_c`, the receiver takes from `c_<c>`.
            let sync = match (ch.kind, kind) {
                (ChannelKind::SyncUni, CommKind::Send { .. }) => format!("{channel}!"),
                (ChannelKind::SyncUni, CommKind::Recv { .. }) => format!("{channel}?"),
                (_, CommKind::Send { .. }) => format!("{channel}_c!"),
                (_, CommKind::Recv { .. }) => format!("c_{channel}?"),
            };
            (Some(sync), None)
        }
        Event::CPEvent { name, .. } => {
            // Computation events translate to a call into the
            // template-local function declared from the matching
            // CompEventDecl. The function body carries the assignments
            // from the Fiducia event body. UPPAAL assignment labels
            // are expressions (not statements), so no trailing `;`.
            (None, Some(format!("{name}()")))
        }
        Event::IEVENT { .. } => {
            // Not exercised by either philosophers variant; the
            // counter encoding lands alongside buffered channels.
            (None, None)
        }
    }
}

/// One Fiducia variable as a UPPAAL declaration. A template-local scalar
/// is `initialised` to its default (`int x = 0;`); an array (`int buf[16];`)
/// and a block-local declaration are not.
pub(super) fn var_decl(v: &AstVarDecl, initialised: bool) -> VarDecl {
    let array = array_dims(&v.type_name);
    let init = if initialised && array.is_empty() {
        Some(Initializer::Expr(uppaal_default(&v.type_name)))
    } else {
        None
    };
    VarDecl {
        ty: TypeExpr::plain((&v.type_name).into()),
        ids: vec![DeclId {
            decl: Declarator {
                name: v.var_name.clone(),
                array,
            },
            init,
        }],
    }
}

/// The UPPAAL scalar type of a Fiducia type: `bool`, else `int` — UPPAAL
/// has no widths. An array's dimension belongs to the declarator
/// (`array_dims`), so its element type is the scalar here.
impl From<&AstType> for Type {
    fn from(t: &AstType) -> Self {
        match t {
            AstType::Primitive(PrimitiveType::Bool) => Type::Bool,
            AstType::Primitive(_) | AstType::Struct(_) => Type::Int,
            AstType::Array { elem, .. } => Type::from(&**elem),
        }
    }
}

/// The declarator's array dimensions, empty for a scalar. `byte buf[16]` in
/// Fiducia becomes `int buf[16];` in UPPAAL.
fn array_dims(t: &AstType) -> Vec<ArrayDim> {
    match t {
        AstType::Array { size, .. } => vec![ArrayDim::Size(match size {
            ArraySize::Lit(n) => Expr::Int(i128::from(*n)),
            ArraySize::Named(name) => Expr::ident(name),
        })],
        _ => Vec::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; everything
/// else → `0`.
fn uppaal_default(t: &AstType) -> Expr {
    match t {
        AstType::Primitive(PrimitiveType::Bool) => Expr::Bool(false),
        _ => Expr::Int(0),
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
    use super::upper_camel;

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
}
