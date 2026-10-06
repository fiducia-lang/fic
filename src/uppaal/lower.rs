//! Fiducia → UPPAAL NTA lowering.
//!
//! Three passes over the symbol table:
//! 1. data-layer constants → global declarations;
//! 2. channels → global declarations (async ones relayed by the
//!    `ChannelAutogen` template);
//! 3. each PD → one template: `fir::flatten_pd` gives the PD's
//!    `Orchestration` (one `Ccfg` per entry point) and [`handler`] prints it
//!    as `Lean4CoreFi`'s handler loop — `init` once, committed, then
//!    `μX.(notified; X)`. Interleaving between PDs is UPPAAL's parallel
//!    composition, as it is the glts's.
//!
//! Translation scheme summary:
//! - Unbuffered `Chan` → native UPPAAL `chan c;`
//! - Computation events → template-local functions; an edge firing the
//!   event carries update label `ev()`
//! - Calls to Pancake imports → a call to a declared UPPAAL function, one
//!   per imported export (see `crate::foreign::pnk`): `requires` become
//!   `assert`s inside it, `ensures retval == E` becomes its `return`. `x =
//!   io.f(a)` becomes `x = io_f(a);`, a guard `[io.p(a)]` becomes
//!   `(io_p(a)) != (0)`, and a discarded-value call becomes a real call too
//!   (for its `assert`s) behind a traceability comment. `requires` is
//!   deliberately not a guard: that would change which edges are enabled,
//!   desynchronising the XTA from the Ccfg it mirrors — an `assert` inside
//!   the call leaves enabledness untouched and only aborts `verifyta` (with
//!   a `file:line` pointer, confirmed empirically — no trace) if a
//!   reachable call actually violates it. Calls to C imports stay opaque (a
//!   comment, or `0` in a guard — #262).
//! - Ccfg edge → transition: the guard printed as is, the event as
//!   `(synchronisation, update)`; a silent edge is unlabelled and `hang`
//!   is an unlabelled self-loop

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;

use crate::ast::{
    ArraySize, ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, PrimitiveType, Process,
    ProcessDecl, Program, ProtectionDomainDecl, Type, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::fir::{flatten_pd, Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::foreign::pnk::ContractTable;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::{Namespace, ProgramScope, SymbolTable};

use super::contract::{pancake_function, Contracts};
use super::xta::{
    self, ArrayDim, DeclId, Declarator, GlobalDecl, Initializer, Instantiation, Location,
    LocationKind, Nta, ProcLocalDecl, Template, Transition, TypeExpr,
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
            ch_b.declarations
                .push(ProcLocalDecl::Var(xta::VarDecl::single(
                    TypeExpr::plain(xta::Type::Bool),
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
        ConstValue::Int(v) => (xta::Type::Int, xta::Expr::Int(i128::from(v))),
        ConstValue::Bool(b) => (xta::Type::Bool, xta::Expr::Bool(b)),
    };
    GlobalDecl::Var(xta::VarDecl::single(
        TypeExpr::constant(ty),
        name,
        Some(init),
    ))
}

/// `chan <name>;` — a global channel declaration.
fn chan_decl(name: &str) -> GlobalDecl {
    GlobalDecl::Var(xta::VarDecl::single(
        TypeExpr::plain(xta::Type::Chan),
        name,
        None,
    ))
}

/// Collect all `Process::Decl` nodes reachable from `p`, walking
/// recursively into `Seq`, `Choice`, `Guard`, and `Prefix`.
fn collect_proc_decls(p: &Process) -> Vec<&VarDecl> {
    let mut out = Vec::new();
    collect_proc_decls_inner(p, &mut out);
    out
}

fn collect_proc_decls_inner<'a>(p: &'a Process, out: &mut Vec<&'a VarDecl>) {
    match p {
        Process::Decl(v) => out.push(v),
        Process::Seq(items) => {
            for i in items {
                collect_proc_decls_inner(i, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                collect_proc_decls_inner(b, out);
            }
            if let Some(d) = default {
                collect_proc_decls_inner(d, out);
            }
        }
        Process::Guard(_, inner) | Process::Prefix(_, inner) => {
            collect_proc_decls_inner(inner, out);
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } => {}
    }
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

    let (processes, vars, events): (&[ProcessDecl], &[VarDecl], &[EvtDecl]) = match program {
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
        for v in collect_proc_decls(&proc.body) {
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

/// `Lean4CoreFi`'s `PDDecl.handler` over the two entry-point graphs:
/// `init` runs once — every location of its graph is committed, so it lands
/// in `notified`'s head in one step, as at boot — then `μX.(notified; X)`:
/// the exit of `notified` rejoins its head.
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
pub(super) fn var_decl(v: &VarDecl, initialised: bool) -> xta::VarDecl {
    let array = array_dims(&v.type_name);
    let init = if initialised && array.is_empty() {
        Some(Initializer::Expr(uppaal_default(&v.type_name)))
    } else {
        None
    };
    xta::VarDecl {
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
impl From<&Type> for xta::Type {
    fn from(t: &Type) -> Self {
        match t {
            Type::Primitive(PrimitiveType::Bool) => xta::Type::Bool,
            Type::Primitive(_) | Type::Struct(_) => xta::Type::Int,
            Type::Array { elem, .. } => xta::Type::from(&**elem),
        }
    }
}

/// The declarator's array dimensions, empty for a scalar. `byte buf[16]` in
/// Fiducia becomes `int buf[16];` in UPPAAL.
fn array_dims(t: &Type) -> Vec<ArrayDim> {
    match t {
        Type::Array { size, .. } => vec![ArrayDim::Size(match size {
            ArraySize::Lit(n) => xta::Expr::Int(i128::from(*n)),
            ArraySize::Named(name) => xta::Expr::ident(name),
        })],
        _ => Vec::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; everything
/// else → `0`.
fn uppaal_default(t: &Type) -> xta::Expr {
    match t {
        Type::Primitive(PrimitiveType::Bool) => xta::Expr::Bool(false),
        _ => xta::Expr::Int(0),
    }
}

/// UPPAAL 5 keywords that are illegal as process/instance/location
/// identifiers.
const UPPAAL_KEYWORDS: &[&str] = &[
    "simulate",
    "system",
    "process",
    "state",
    "init",
    "trans",
    "guard",
    "sync",
    "assign",
    "urgent",
    "committed",
    "broadcast",
    "chan",
    "clock",
    "int",
    "bool",
    "void",
    "const",
    "meta",
    "for",
    "while",
    "do",
    "if",
    "else",
    "return",
    "true",
    "false",
    "deadlock",
    "not",
    "and",
    "or",
    "imply",
];

/// Return a UPPAAL-safe instance name for a PD, appending `_pd` when
/// the raw name is a UPPAAL 5 reserved keyword (e.g. `simulate`).
fn uppaal_safe_name(pd_name: &str) -> String {
    if UPPAAL_KEYWORDS.contains(&pd_name) {
        format!("{pd_name}_pd")
    } else {
        pd_name.to_owned()
    }
}

/// Return a UPPAAL-safe location display name: `proc init`'s head
/// location would otherwise render as the keyword `init`.
fn uppaal_safe_location(name: &str) -> String {
    if UPPAAL_KEYWORDS.contains(&name) {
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

    use super::{handler, lower, lower_pd, upper_camel, Automaton, Contracts};

    use crate::fir::flatten_pd;
    use crate::foreign::pnk::ContractTable;
    use crate::foreign::ForeignModules;
    use crate::pass::const_eval::eval;
    use crate::pass::symtab::build as build_symtab;
    use crate::uppaal::testing::{accepted, decl_text, load_in_verifyta, project, verifyta};
    use crate::uppaal::xml::serialize;
    use crate::uppaal::xta::{LocationKind, Transition};

    const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

    /// The `pd` template's automaton for one program.
    fn automaton(fi: &str) -> Automaton {
        let fiducia = project(FIS, "pd", fi);
        let foreign = ForeignModules::new();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let orchestration = flatten_pd("pd", &fiducia.programs[0].program).expect("flattens");
        let no_contracts = ContractTable::default();
        let contracts = Contracts {
            pd: "pd",
            contracts: &no_contracts,
        };
        handler("pd", &orchestration, &table.system().chans, &contracts)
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
        for expected in ["Init", "init_exit", "Notified", "exit"] {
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
        let foreign = ForeignModules::new();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let peer = &fiducia.system.protection_domains[1];
        let template =
            lower_pd(peer, None, &table.system().chans, &ContractTable::default()).expect("stub");
        assert_eq!(template.locations.len(), 1);
        assert_eq!(template.locations[0].id, "peer_init");
        assert_eq!(template.locations[0].name, "Init");
        assert_eq!(template.locations[0].kind, LocationKind::Normal);
        assert_eq!(template.init, "peer_init");
        assert!(template.transitions.is_empty());
    }

    const HEX_AND_COMPLEMENT: &str = "
        x: int;
        evt mask: x = (0x10 & ~x) | (x >> 2);
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { mask -> Notified(); }
    ";

    /// UPPAAL has neither hexadecimal literals nor `~`: a hex literal lowers
    /// to its decimal value and `~x` to `-x - 1`.
    #[test]
    fn hex_and_complement_lower_to_what_uppaal_reads() {
        let fiducia = project(FIS, "pd", HEX_AND_COMPLEMENT);
        let foreign = ForeignModules::new();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let env = eval(&table).expect("constants fold");
        let nta = lower(&table, &env, &ContractTable::default()).unwrap();
        let pd = nta.templates.iter().find(|t| t.name == "Pd").unwrap();
        let decls = decl_text(&pd.declarations);
        assert!(
            decls.contains("x = ((16) & ((-(x)) - (1))) | ((x) >> (2));"),
            "{decls}"
        );
        let Some(verifyta) = verifyta() else {
            eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
            return;
        };
        let model = serialize(&nta);
        let text = load_in_verifyta(&verifyta, &model);
        assert!(accepted(&text), "verifyta rejected the model:\n{text}");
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
}
