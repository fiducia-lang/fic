//! Fiducia → UPPAAL NTA transpilation.
//!
//! Three passes over `tast`, beside the Ccfg:
//! 1. data-layer constants → global declarations;
//! 2. channels → global declarations (async ones relayed by the
//!    `ChannelAutogen` template);
//! 3. each PD → one template: its `Orchestration` (one graph per entry
//!    point) is printed by [`handler`]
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
//!   event carries update label `name()`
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

use crate::ast::{ChannelKind, PrimitiveType, ProtectionDomainDecl};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location as LocationId};
use crate::ccfg::system::{Orchestration, System};
use crate::foreign::contract::ContractTable;
use crate::rast::{ForeignFnRef, LocalKind};
use crate::tast::{Channel, Comm, Event, ProgramView, Tast, Ty};
use crate::ty::value::ConstValue;

use super::contract::{pancake_function, Contracts};
use super::xta::{
    ArrayDim, DeclId, Declarator, Expr, GlobalDecl, Initializer, Instantiation, Location,
    LocationKind, Nta, ProcLocalDecl, Template, Transition, Type, TypeExpr, VarDecl, KEYWORDS,
};

/// Transpile a typed Fiducia project and its graphs to a UPPAAL NTA.
///
/// `contracts` supplies the contracts declared as functions for calls into
/// Pancake imports (see `crate::foreign::pnk`); an empty table leaves every
/// foreign call opaque. Pure: no I/O, so the benchmark can time it without
/// file-system noise.
#[must_use]
pub fn transpile(tast: &Tast, ccfg: &System, contracts: &ContractTable) -> Nta {
    let mut nta = Nta::default();
    let mut ch_template = transpile_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();

    // Pass 0: data-layer constants → global declarations, folded to
    // their values (guard expressions reference them by name).
    for c in tast.consts.iter() {
        nta.global_declarations.push(const_decl(&c.name, &c.value));
    }

    // Pass 1: channels → global declarations.
    for ch in tast.chans.iter() {
        transpile_channel(&mut nta, ch, &mut ch_template);
    }

    // Pass 2: PDs → templates.
    for (id, pd) in tast.pds.iter_enumerated() {
        let program = tast.programs.iter_enumerated().find(|(_, p)| p.pd == id);
        let program = program.map(|(prog, program)| {
            let names = ProgramView { tast, program };
            (names, ccfg.programs[prog].as_ref())
        });
        let template = transpile_pd(pd, program, contracts);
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

    nta
}

/// Add the global declaration line(s) for one Fiducia channel.
fn transpile_channel(nta: &mut Nta, ch: &Channel, ch_b: &mut Template) {
    if ch.buffer.is_some() {
        // A buffered channel is not modelled; the comment marks it in the
        // model.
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
    program: Option<(ProgramView<'_>, Option<&Orchestration>)>,
    contracts: &ContractTable,
) -> Template {
    let names = program.map(|(names, _)| names);
    let name = upper_camel(&pd.name);
    let mut declarations = Vec::new();
    let render = Contracts { contracts };

    // Globals, then process `x: T;` locals hoisted for the guards to read;
    // the first declaration of a name wins.
    if let Some(names) = names {
        let program = names.program;
        let mut seen_vars: HashSet<&str> = HashSet::new();
        let hoisted = program.processes.iter().flat_map(|p| {
            p.locals
                .iter()
                .filter(|v| v.kind == LocalKind::Decl)
                .map(|v| (&v.name, &v.ty))
        });
        let globals = program.globals.iter().map(|v| (&v.name, &v.ty));
        for (var, ty) in globals.chain(hoisted) {
            if seen_vars.insert(var) {
                let decl = var_decl(names, ty, var, true);
                declarations.push(ProcLocalDecl::Var(decl));
            }
        }
    }

    // One declared function per contracted function this PD imports,
    // before the event functions that call them: `requires` become
    // `assert`s, the deterministic `ensures` becomes the `return`.
    if let Some(names) = names {
        let mut declared = Vec::new();
        for import in names.program.imports.iter() {
            for index in (0u32..).take(import.phi.len()) {
                let f = ForeignFnRef {
                    module: import.module,
                    index,
                };
                if let Some(contract) = contracts.contract(f) {
                    declared.push((import.alias.as_str(), contract));
                }
            }
        }
        declared.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        for (alias, contract) in declared {
            declarations.push(ProcLocalDecl::Fn(pancake_function(alias, contract)));
        }
    }

    // Computation events as template-local functions, called from the
    // update labels `transpile_event` writes.
    if let Some(names) = names {
        for evt in names.program.events.iter() {
            declarations.push(ProcLocalDecl::Fn(render.event_function(names, evt)));
        }
    }

    // No processes, no entry points: a stub `Init` location keeps the
    // template loadable.
    let Some((names, Some(orchestration))) = program else {
        return one_location(name, format!("{}_init", pd.name), declarations);
    };
    let automaton = handler(&pd.name, orchestration, names, &render);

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
    names: ProgramView<'_>,
    contracts: &Contracts<'_>,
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
        names,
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

    transpile_graph(
        pd,
        Graph::Notified,
        &orchestration.notified,
        names,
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
fn transpile_graph(
    pd: &str,
    graph: Graph,
    ccfg: &Ccfg,
    names: ProgramView<'_>,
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
            .push(transpile_edge(pd, graph, e, names, contracts));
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
fn transpile_edge(
    pd: &str,
    graph: Graph,
    edge: &Edge,
    names: ProgramView<'_>,
    contracts: &Contracts<'_>,
) -> Transition {
    let (sync, update) = match &edge.label {
        None | Some(Label::Hang) => (None, None),
        Some(Label::Event(event)) => transpile_event(names, event),
    };
    Transition {
        source: location_id(pd, graph, edge.src),
        target: location_id(pd, graph, edge.target),
        guard: edge
            .guard
            .as_ref()
            .map(|g| contracts.guard(names, edge.process, g)),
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

/// Transpile one event use-site to its UPPAAL transition labels:
/// `(synchronisation, update)`.
fn transpile_event(names: ProgramView<'_>, event: &Event) -> (Option<String>, Option<String>) {
    match event {
        Event::Comm(comm @ (Comm::Send { chan, .. } | Comm::Recv { chan, .. })) => {
            let ch = names.chan(*chan);
            let channel = &ch.name;
            let send = matches!(comm, Comm::Send { .. });
            // An async channel is relayed by the `ChannelAutogen` template:
            // the sender offers on `<c>_c`, the receiver takes from `c_<c>`.
            let sync = match (ch.kind, send) {
                (ChannelKind::SyncUni, true) => format!("{channel}!"),
                (ChannelKind::SyncUni, false) => format!("{channel}?"),
                (_, true) => format!("{channel}_c!"),
                (_, false) => format!("c_{channel}?"),
            };
            (Some(sync), None)
        }
        Event::Comp { event, .. } => {
            // The event's template-local function; an update label is an
            // expression, so no `;`.
            (
                None,
                Some(format!("{}()", names.program.events[*event].name)),
            )
        }
        Event::Irq { .. } => {
            // Not exercised by either philosophers variant; the
            // counter encoding lands alongside buffered channels.
            (None, None)
        }
    }
}

/// One Fiducia variable as a UPPAAL declaration. A template-local scalar
/// is `initialised` to its default (`int x = 0;`); an array (`int buf[16];`)
/// and a block-local declaration are not.
pub(super) fn var_decl(names: ProgramView<'_>, ty: &Ty, name: &str, initialised: bool) -> VarDecl {
    let array = array_dims(names, ty);
    let init = if initialised && array.is_empty() {
        Some(Initializer::Expr(uppaal_default(ty)))
    } else {
        None
    };
    VarDecl {
        ty: TypeExpr::plain(ty.into()),
        ids: vec![DeclId {
            decl: Declarator {
                name: name.to_owned(),
                array,
            },
            init,
        }],
    }
}

/// The UPPAAL scalar type of a Fiducia type: `bool`, else `int` — UPPAAL
/// has no widths. An array's dimension belongs to the declarator
/// (`array_dims`), so its element type is the scalar here.
impl From<&Ty> for Type {
    fn from(t: &Ty) -> Self {
        match t {
            Ty::Prim(PrimitiveType::Bool) => Type::Bool,
            Ty::Prim(_) | Ty::Addr(_) | Ty::Struct(_) => Type::Int,
            Ty::Array { elem, .. } => Type::from(&**elem),
        }
    }
}

/// The declarator's array dimensions, empty for a scalar: the length as
/// written, a const by its name. `byte buf[16]` in Fiducia becomes
/// `int buf[16];` in UPPAAL.
fn array_dims(names: ProgramView<'_>, t: &Ty) -> Vec<ArrayDim> {
    match t {
        Ty::Array { len, .. } => vec![ArrayDim::Size(match len.written {
            Some(c) => Expr::ident(&names.tast.consts[c].name),
            None => Expr::Int(i128::from(len.len)),
        })],
        _ => Vec::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; everything
/// else → `0`.
fn uppaal_default(t: &Ty) -> Expr {
    match t {
        Ty::Prim(PrimitiveType::Bool) => Expr::Bool(false),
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
    use std::collections::HashSet;

    use super::{handler, transpile_pd, upper_camel, Automaton, Contracts};

    use crate::ast::{Fiducia, PdProgram};
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::parser::{parse_program, parse_system};
    use crate::rast::{Idx, ProgId};
    use crate::tast::tree::built;
    use crate::tast::ProgramView;
    use crate::xta_backend::xta::{LocationKind, Transition};

    /// A system with one program, that of `pd`.
    fn project(fis: &str, pd: &str, fi: &str) -> Fiducia {
        let mut system = parse_system(fis).expect("fis parses");
        system.filename = "test.fis".to_owned();
        let mut program = parse_program(fi).expect("fi parses");
        program.filename = format!("{pd}.fi");
        program.resolve_imports_as_written();
        Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: pd.to_owned(),
                program,
            }],
        }
    }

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
        let names = ProgramView {
            tast: &tast,
            program: &tast.programs[ProgId::new(0)],
        };
        let ccfg = build_ccfg(&tast).expect("builds the ccfg");
        let orchestration = ccfg.programs[ProgId::new(0)].as_ref().expect("processes");
        let no_contracts = ContractTable::default();
        let contracts = Contracts {
            contracts: &no_contracts,
        };
        handler("pd", orchestration, names, &contracts)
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
        proc Notified() { a -> Notified(); }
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

    #[test]
    fn init_locations_are_committed_notified_are_not() {
        let a = automaton(LOOP);
        for l in &a.locations {
            assert_eq!(
                l.kind == LocationKind::Committed,
                l.id.starts_with("pd_init_"),
                "{}",
                l.id
            );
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
            proc Init() { ball!0 -> Skip; }
            @bind(microkit.notified)
            proc Notified() {
                ball?x -> tally -> Skip;
                [rounds < ROUNDS] ball!0 -> Notified()
             default Skip;
            }
            ",
        );
        let to_exit: Vec<_> = a
            .transitions
            .iter()
            .filter(|t| t.target == "pd_notified_1")
            .collect();
        assert_eq!(to_exit.len(), 2, "{to_exit:?}");
        let serve = to_exit
            .iter()
            .find(|t| t.sync.is_some())
            .expect("the guarded send");
        assert_eq!(serve.guard.as_deref(), Some("(rounds) < (ROUNDS)"));
        assert_eq!(serve.sync.as_deref(), Some("ball_c!"));
        let fallthrough = to_exit
            .iter()
            .find(|t| t.sync.is_none())
            .expect("the default");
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
    fn pd_without_program_keeps_the_stub() {
        let fiducia = project(FIS, "pd", LOOP);
        let peer = &fiducia.system.protection_domains[1];
        let template = transpile_pd(peer, None, &ContractTable::default());
        assert_eq!(template.locations.len(), 1);
        assert_eq!(template.locations[0].id, "peer_init");
        assert_eq!(template.locations[0].name, "Init");
        assert_eq!(template.locations[0].kind, LocationKind::Normal);
        assert_eq!(template.init, "peer_init");
        assert!(template.transitions.is_empty());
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
        let program = &tast.programs[ProgId::new(0)];
        let names = ProgramView {
            tast: &tast,
            program,
        };
        let no_contracts = ContractTable::default();
        let contracts = Contracts {
            contracts: &no_contracts,
        };
        let body = contracts
            .event_function(names, program.events.iter().next().expect("one event"))
            .to_string();
        let vaddr = program.mappings.iter().next().expect("one mapping").vaddr;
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
        let program = &tast.programs[ProgId::new(0)];
        let names = ProgramView {
            tast: &tast,
            program,
        };
        let no_contracts = ContractTable::default();
        let contracts = Contracts {
            contracts: &no_contracts,
        };
        let body = contracts
            .event_function(names, program.events.iter().next().expect("one event"))
            .to_string();
        assert!(body.contains("x = /* m.paddr */ 0;"), "{body}");
    }
}
