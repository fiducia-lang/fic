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
//!   `(io_p(a)) != 0`, and a discarded-value call becomes a real call too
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
    BinaryOp, CExpr, ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, Expr, ExprKind, Lit,
    PrimitiveType, Process, ProcessDecl, Program, ProtectionDomainDecl, Statement, Type, UnaryOp,
    VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::fir::{flatten_pd, Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::foreign::pnk::contract::FnContract;

use crate::foreign::pnk::ContractTable;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::{Namespace, ProgramScope, SymbolTable};

use super::xta::{
    self, ArrayDim, AssignOp, BlockLocalDecl, DeclId, Declarator, FnDecl, GlobalDecl, Initializer,
    Instantiation, Location, LocationKind, Nta, Param, ProcLocalDecl, Stmt, Template, Transition,
    TypeExpr,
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
    {
        for c in system.consts.iter() {
            match env.const_values.get(&c.name) {
                Some(ConstValue::Int(v)) => {
                    nta.global_declarations
                        .push(GlobalDecl::Var(xta::VarDecl::single(
                            TypeExpr::constant(xta::Type::Int),
                            &c.name,
                            Some(xta::Expr::Int(i128::from(*v))),
                        )));
                }
                Some(ConstValue::Bool(b)) => {
                    nta.global_declarations
                        .push(GlobalDecl::Var(xta::VarDecl::single(
                            TypeExpr::constant(xta::Type::Bool),
                            &c.name,
                            Some(xta::Expr::Bool(*b)),
                        )));
                }
                None => {}
            }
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
    let id = ch_b.init.clone();
    match &ch.buffer {
        None => {
            // Unbuffered channel — pure rendezvous in UPPAAL.
            match &ch.kind {
                /*
                Add channels to the Channel template
                for each channel:
                    that has no _c prefix or suffix : ignore (synchronous, no channel needed)
                    that ends in _c : Add a boolean <chan>_c_rx to the Channel local decls
                        Add a transition to the Channel template, with synchronization <chan>_c?
                        and update <chan>_rx = 1.
                    that begins with c_ : Add a transition to the Channel template with sync c_<chan>! and
                    guard <chan>_rx, and update <chan>_rx = 0.
                */
                ChannelKind::SyncUni => {
                    nta.global_declarations.push(chan_decl(&ch.name));
                }
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    nta.global_declarations
                        .push(chan_decl(&format!("{}_c", ch.name)));
                    ch_b.declarations
                        .push(ProcLocalDecl::Var(xta::VarDecl::single(
                            TypeExpr::plain(xta::Type::Bool),
                            format!("{}_c_rx", ch.name),
                            None,
                        )));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: None,
                        sync: Some(format!("{}_c?", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 1", ch.name).to_owned()),
                    });
                    nta.global_declarations
                        .push(chan_decl(&format!("c_{}", ch.name)));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: Some(format!("{}_c_rx", ch.name).to_owned()),
                        sync: Some(format!("c_{}!", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 0", ch.name).to_owned()),
                    });
                } // ChannelKind::AsyncBi => {
                  //     nta.global_declarations.push(format!("chan {}_{}_{}_c;", ch.name, ch.sender, ch.receiver));
                  //     ch_b.declarations.push(format!("bool {}_{}_{}_c_rx;", ch.name, ch.sender, ch.receiver));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: None,
                  //         sync: Some(format!("{}_{}_{}_c?", ch.name, ch.sender, ch.receiver)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 1", ch.name, ch.sender, ch.receiver))
                  //     });

                  //     nta.global_declarations.push(format!("chan {}_{}_{}_c;", ch.name, ch.receiver, ch.sender));
                  //     ch_b.declarations.push(format!("bool {}_{}_{}_c_rx;", ch.name, ch.receiver, ch.sender));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: None,
                  //         sync: Some(format!("{}_{}_{}_c?", ch.name, ch.receiver, ch.sender)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 1", ch.name, ch.receiver, ch.sender))
                  //     });

                  //     nta.global_declarations.push(format!("chan c_{}_{}_{};", ch.name, ch.sender, ch.receiver));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: Some(format!("{}_{}_{}_c_rx", ch.name,  ch.sender, ch.receiver)),
                  //         sync: Some(format!("c_{}_{}_{}!", ch.name, ch.sender, ch.receiver)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 0", ch.name, ch.sender, ch.receiver))
                  //     });

                  //     nta.global_declarations.push(format!("chan c_{}_{}_{};", ch.name, ch.receiver, ch.sender));
                  //     ch_b.transitions.push(Transition {
                  //         source: id.clone(),
                  //         target: id.clone(),
                  //         guard: Some(format!("{}_{}_{}_c_rx", ch.name, ch.receiver, ch.sender)),
                  //         sync: Some(format!("c_{}_{}_{}!", ch.name, ch.receiver, ch.sender)),
                  //         update: Some(format!("{}_{}_{}_c_rx := 0", ch.name, ch.receiver, ch.sender))
                  //     });
                  // }
            }
        }
        Some(_) => {
            // Buffered channels (Async ... via N) need a counter
            // encoding. The capacity is not yet surfaced through the
            // AST in a form usable here; defer until the first demo
            // exercises this path. Until then, leave a placeholder
            // comment so the omission is visible in the generated XML.
            nta.global_declarations.push(GlobalDecl::Comment(format!(
                "TODO: buffered chan `{}` not yet translated",
                ch.name
            )));
        }
    }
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

    let processes: &[ProcessDecl] = match program {
        Some(p) => &p.processes,
        None => &[],
    };
    let vars: &[VarDecl] = match program {
        Some(p) => &p.vars,
        None => &[],
    };
    let events: &[EvtDecl] = match program {
        Some(p) => &p.events,
        None => &[],
    };

    // Top-level vars become template-local declarations.
    // Process-body Decl nodes (e.g. `rx1: bool;` inside a proc) are also
    // hoisted here — they have no control-flow impact but are referenced
    // by guard expressions on transitions.
    let mut seen_vars: HashSet<&str> = HashSet::new();
    for v in vars {
        if seen_vars.insert(v.var_name.as_str()) {
            declarations.push(ProcLocalDecl::Var(var_decl(v)));
        }
    }
    for proc in processes {
        for v in collect_proc_decls(&proc.body) {
            if seen_vars.insert(v.var_name.as_str()) {
                declarations.push(ProcLocalDecl::Var(var_decl(v)));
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
        let id = format!("{}_init", pd.name);
        return Ok(Template {
            name,
            params: Vec::new(),
            declarations,
            locations: vec![Location {
                id: id.clone(),
                name: "Init".to_string(),
                invariant: None,
                kind: LocationKind::Normal,
            }],
            init: id,
            transitions: Vec::new(),
        });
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
    let init = "InitChannel".to_owned();
    Template {
        name: "ChannelAutogen".to_owned(),
        params: Vec::new(),
        declarations: Vec::new(),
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
        Event::CMEvent {
            channel,
            kind: CommKind::Send { .. },
            ..
        } => {
            let ch: &ChannelDecl = channels.get(channel).expect("Unknown channel type");
            let ch_kind = ch.kind;
            // let ch_tx = ch.sender.clone();
            // let ch_rx = ch.receiver.clone();
            match ch_kind {
                ChannelKind::SyncUni => (Some(format!("{channel}!")), None),
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    (Some(format!("{channel}_c!")), None)
                } // ChannelKind::AsyncBi => (Some(format!("{channel}_{ch_tx}_{ch_rx}_c!")), None),
            }
        }
        Event::CMEvent {
            channel,
            kind: CommKind::Recv { .. },
            ..
        } => {
            let ch: &ChannelDecl = channels.get(channel).expect("Unknown channel type");
            let ch_kind = ch.kind;
            // let ch_tx = ch.sender.clone();
            // let ch_rx = ch.receiver.clone();
            match ch_kind {
                ChannelKind::SyncUni => (Some(format!("{channel}?")), None),
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    (Some(format!("c_{channel}?")), None)
                } // ChannelKind::AsyncBi => (Some(format!("c_{channel}_{ch_rx}_{ch_tx}?")), None),
            }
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

/// One PD-template-local UPPAAL function for a Pancake export: `requires`
/// clauses become `assert`s (one each, so a violation's `file:line` names
/// the specific clause), then the deterministic `ensures` becomes the
/// `return` — a `Term::Param` prints as its own name, exactly the
/// function's formal parameter, no call-site substitution needed. `void`
/// when there is no deterministic retval (called only for its `assert`s,
/// in statement position).
fn pancake_function(alias: &str, contract: &FnContract) -> FnDecl {
    let params = contract
        .params
        .iter()
        .map(|p| Param::value(TypeExpr::plain(xta::Type::Int), p))
        .collect();
    let mut body: Vec<Stmt> = contract
        .requires
        .iter()
        .map(|clause| Stmt::Assert(xta::Expr::Verbatim(clause.to_uppaal())))
        .collect();
    let ret = match &contract.retval {
        Some(e) => {
            body.push(Stmt::Return(Some(xta::Expr::Verbatim(e.to_uppaal()))));
            xta::Type::Int
        }
        None => xta::Type::Void,
    };
    FnDecl {
        ret: TypeExpr::plain(ret),
        name: format!("{alias}_{}", contract.name),
        params,
        locals: Vec::new(),
        body,
    }
}

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; a Pancake call in boolean
/// position becomes `(call) != 0` (see [`Contracts::call`]) since the
/// declared function always returns the Pancake word ABI's `int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// Renders expressions and event bodies for one PD, calling the declared
/// function (see [`pancake_function`]) for every call into a Pancake import
/// (`crate::foreign::pnk`). Every guard string — a branch guard and the
/// negated default the Ccfg carries alike — passes through here, so this is
/// the one place a Pancake call ever gets rendered.
struct Contracts<'a> {
    pd: &'a str,
    contracts: &'a ContractTable,
}

impl Contracts<'_> {
    /// Translate one `evt` declaration into a template-local UPPAAL
    /// function. Assignments translate directly; a call whose value is
    /// discarded has no model effect and lands as a comment (with its
    /// contract, for traceability, when it is a Pancake call), so the
    /// algebra still records that the event fired.
    fn event_function(&self, ev: &EvtDecl) -> FnDecl {
        FnDecl {
            ret: TypeExpr::plain(xta::Type::Void),
            name: ev.name.clone(),
            params: Vec::new(),
            locals: Vec::new(),
            body: ev.body.iter().flat_map(|s| self.stmt(s)).collect(),
        }
    }

    /// One Fiducia statement as UPPAAL statements. A call whose value is
    /// discarded expands to several: its traceability comment, one line per
    /// contract clause, then the call itself.
    fn stmt(&self, s: &Statement) -> Vec<Stmt> {
        match s {
            Statement::Decl(d) => vec![Stmt::Decl(BlockLocalDecl::Var(xta::VarDecl {
                ty: TypeExpr::plain(uppaal_type(&d.type_name)),
                ids: vec![DeclId {
                    decl: Declarator {
                        name: d.var_name.clone(),
                        array: array_dims(&d.type_name),
                    },
                    init: None,
                }],
            }))],
            Statement::Assign(a) => vec![Stmt::Expr(xta::Expr::assign(
                xta::Expr::ident(&a.var_name),
                AssignOp::Assign,
                self.expr(&a.rhs, Cx::Int),
            ))],
            Statement::Call(c) => match self.contracts.contract(self.pd, &c.alias, &c.fn_name) {
                Some(contract) => {
                    let mut out = vec![Stmt::Comment(format!(
                        "{}.{}(): Pancake call",
                        c.alias, c.fn_name
                    ))];
                    for clause in &contract.clause_texts {
                        out.push(Stmt::Comment(format!("  {clause}")));
                    }
                    out.push(Stmt::Expr(xta::Expr::Call {
                        name: format!("{}_{}", c.alias, c.fn_name),
                        args: c.args.iter().map(|a| self.expr(a, Cx::Int)).collect(),
                    }));
                    out
                }
                None => vec![Stmt::Comment(format!("{}.{}();", c.alias, c.fn_name))],
            },
        }
    }

    /// A transition guard: boolean context. Guards are transition *labels*,
    /// so they leave this module as text.
    fn guard(&self, e: &Expr) -> String {
        self.expr(e, Cx::Bool).to_string()
    }

    fn expr(&self, e: &Expr, cx: Cx) -> xta::Expr {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => xta::Expr::Bool(*b),
            ExprKind::Lit(Lit::Int(n)) => xta::Expr::Int(i128::from(*n)),
            // Hexadecimal is a spelling, not a value: keep it as written.
            ExprKind::Lit(Lit::Hex(n)) => xta::Expr::Verbatim(format!("{n:#x}")),
            ExprKind::Var(name) => xta::Expr::ident(name),
            ExprKind::Call(c) => self.call(c, cx),
            ExprKind::Sizeof(_) => xta::Expr::Verbatim("/* sizeof */ 0".to_string()),
            ExprKind::Unary { op, operand } => {
                let (op, inner) = match op {
                    UnaryOp::Neg => (xta::UnOp::Neg, Cx::Int),
                    UnaryOp::Not => (xta::UnOp::Not, Cx::Bool),
                    // UPPAAL has no bitwise complement in this printer's
                    // subset; keep the C spelling.
                    UnaryOp::BitNot => {
                        return xta::Expr::Verbatim(format!("~({})", self.expr(operand, Cx::Int)))
                    }
                };
                xta::Expr::unary(op, self.expr(operand, inner))
            }
            ExprKind::Field { expr, field } => xta::Expr::Field {
                base: Box::new(self.expr(expr, Cx::Int)),
                name: field.clone(),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let (op, inner) = match op {
                    BinaryOp::Add => (xta::BinOp::Add, Cx::Int),
                    BinaryOp::Sub => (xta::BinOp::Sub, Cx::Int),
                    BinaryOp::Mul => (xta::BinOp::Mul, Cx::Int),
                    BinaryOp::Div => (xta::BinOp::Div, Cx::Int),
                    BinaryOp::Mod => (xta::BinOp::Mod, Cx::Int),
                    BinaryOp::Eq => (xta::BinOp::Eq, Cx::Int),
                    BinaryOp::Ne => (xta::BinOp::Ne, Cx::Int),
                    BinaryOp::Lt => (xta::BinOp::Lt, Cx::Int),
                    BinaryOp::Le => (xta::BinOp::Le, Cx::Int),
                    BinaryOp::Gt => (xta::BinOp::Gt, Cx::Int),
                    BinaryOp::Ge => (xta::BinOp::Ge, Cx::Int),
                    BinaryOp::And => (xta::BinOp::And, Cx::Bool),
                    BinaryOp::Or => (xta::BinOp::Or, Cx::Bool),
                    // Bit operators sit outside the printer's operator set.
                    BinaryOp::BitAnd => return self.bitwise(lhs, "&", rhs),
                    BinaryOp::BitOr => return self.bitwise(lhs, "|", rhs),
                    BinaryOp::BitXor => return self.bitwise(lhs, "^", rhs),
                    BinaryOp::Shl => return self.bitwise(lhs, "<<", rhs),
                    BinaryOp::Shr => return self.bitwise(lhs, ">>", rhs),
                };
                xta::Expr::binary(op, self.expr(lhs, inner), self.expr(rhs, inner))
            }
        }
    }

    /// A bit operator, rendered the way the operator set would render it.
    fn bitwise(&self, lhs: &Expr, sym: &str, rhs: &Expr) -> xta::Expr {
        xta::Expr::Verbatim(format!(
            "({}) {sym} ({})",
            self.expr(lhs, Cx::Int),
            self.expr(rhs, Cx::Int)
        ))
    }

    /// A call in expression position. A Pancake import's call becomes a
    /// call to its declared function (see [`pancake_function`]) — `assert`s
    /// and all — with the rendered arguments passed as real UPPAAL call
    /// arguments; any other import stays opaque (`0`, as before — #262).
    /// The contract checks in `crate::foreign::pnk` guarantee a retval
    /// exists for every value-position call, so the fallback below is
    /// unreachable for validated projects.
    fn call(&self, c: &CExpr, cx: Cx) -> xta::Expr {
        let Some(contract) = self.contracts.contract(self.pd, &c.alias, &c.fn_name) else {
            return xta::Expr::Verbatim(format!("/* {}.{}() */ 0", c.alias, c.fn_name));
        };
        if contract.retval.is_none() {
            return xta::Expr::Verbatim(format!(
                "/* {}.{}(): no deterministic contract */ 0",
                c.alias, c.fn_name
            ));
        }
        let call = xta::Expr::Call {
            name: format!("{}_{}", c.alias, c.fn_name),
            args: c.args.iter().map(|a| self.expr(a, Cx::Int)).collect(),
        };
        match cx {
            Cx::Bool => xta::Expr::Verbatim(format!("({call}) != 0")),
            Cx::Int => call,
        }
    }
}

/// One Fiducia variable as a UPPAAL declaration. An array declares without
/// an initialiser (`int buf[16];`), a scalar with its default (`int x = 0;`).
fn var_decl(v: &VarDecl) -> xta::VarDecl {
    let array = array_dims(&v.type_name);
    let init = if array.is_empty() {
        Some(Initializer::Expr(uppaal_default(&v.type_name)))
    } else {
        None
    };
    xta::VarDecl {
        ty: TypeExpr::plain(uppaal_type(&v.type_name)),
        ids: vec![DeclId {
            decl: Declarator {
                name: v.var_name.clone(),
                array,
            },
            init,
        }],
    }
}

/// Map a Fiducia type to a UPPAAL scalar type. UPPAAL has only
/// `bool` and `int` (with optional ranges), so all integer widths
/// collapse to `int`.
fn uppaal_type(t: &Type) -> xta::Type {
    match t {
        Type::Primitive(PrimitiveType::Bool) => xta::Type::Bool,
        Type::Primitive(_) | Type::Struct(_) => xta::Type::Int,
        // UPPAAL has arrays (`int a[N]`); the element type is the scalar here
        // and the `[N]` dimension belongs to the declarator (`array_dims`).
        Type::Array { elem, .. } => uppaal_type(elem),
    }
}

/// The declarator's array dimensions, empty for a scalar. `byte buf[16]` in
/// Fiducia becomes `int buf[16];` in UPPAAL.
fn array_dims(t: &Type) -> Vec<ArrayDim> {
    match t {
        Type::Array { size, .. } => vec![ArrayDim::Size(xta::Expr::Verbatim(size.to_string()))],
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

    use super::{handler, lower, lower_pd, upper_camel, Automaton, Contracts, ProcLocalDecl};

    /// A template's declarations as one block of text, for the assertions
    /// below to match against.
    fn decl_text(decls: &[ProcLocalDecl]) -> String {
        decls
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }
    use std::path::{Path, PathBuf};

    use crate::ast::{Fiducia, PdProgram};
    use crate::fir::flatten_pd;
    use crate::foreign::pnk::ContractTable;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::const_eval::eval;
    use crate::pass::symtab::build as build_symtab;
    use crate::uppaal::xta::{LocationKind, Transition};

    const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

    fn project(fi: &str) -> Fiducia {
        let mut system = parse_system(FIS).expect("fis parses");
        system.filename = "test.fis".to_owned();
        let mut program = parse_program(fi).expect("fi parses");
        program.filename = "pd.fi".to_owned();
        Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "pd".to_owned(),
                program,
            }],
        }
    }

    /// The `pd` template's automaton for one program.
    fn automaton(fi: &str) -> Automaton {
        let fiducia = project(fi);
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
        let fiducia = project(LOOP);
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

    /// The demo's Pancake module, with its contracts.
    const SOURCE: &str = "\
export fun 1 say_ping() { @dbg(0, 0, 0, 1); return 0; }
export fun 1 tally(1 r) {
    /@ requires 0 <= r && r < ROUNDS @/
    /@ ensures retval == r + 1 @/
    return r + 1;
}
export fun 1 keep_playing(1 r) {
    /@ requires 0 <= r @/
    /@ ensures retval == (r < ROUNDS ? 1 : 0) @/
    return r < ROUNDS;
}
";

    /// The store holding `pingpong.pnk`, read by the Pancake reader.
    fn pancake_module() -> ForeignModules {
        let mut foreign = ForeignModules::new();
        foreign.insert(
            parse_foreign(
                SOURCE,
                Path::new("pingpong.pnk"),
                PathBuf::from("pingpong.pnk"),
                ForeignLang::Pancake,
            )
            .unwrap(),
        );
        foreign
    }

    #[test]
    fn pancake_contracts_become_declared_functions() {
        let mut system = parse_system(
            "const ROUNDS: int = 5;\nProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;\nSystem = ping ||| pong;",
        )
        .unwrap();
        system.filename = "test.fis".to_owned();
        let mut program = parse_program(
            r#"
import "pingpong.pnk" as io;
rounds: int;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds)] ball!0 -> Notified()
 default Skip;
}
"#,
        )
        .unwrap();
        program.filename = "ping.fi".to_owned();
        program.resolve_imports_as_written();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        };
        let foreign = pancake_module();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let env = eval(&table).expect("constants fold");
        let contracts = ContractTable::build(&table).unwrap();

        let nta = lower(&table, &env, &contracts).unwrap();
        let ping = nta.templates.iter().find(|t| t.name == "Ping").unwrap();
        let decls = decl_text(&ping.declarations);
        // The declared function: requires as assert(s), ensures as the return.
        assert!(
            decls.contains("int io_tally(int r) {\n    assert(((0) <= (r)) && ((r) < (ROUNDS)));\n    return (r) + (1);\n}"),
            "{decls}"
        );
        // The event calls it, real arguments, no textual substitution.
        assert!(decls.contains("rounds = io_tally(rounds);"), "{decls}");
        assert!(
            decls.contains("// io.say_ping(): Pancake call\n    io_say_ping();"),
            "{decls}"
        );
        let guards: Vec<&str> = ping
            .transitions
            .iter()
            .filter_map(|t| t.guard.as_deref())
            .collect();
        // The predicate's condition guards the send, `!= 0` since the
        // declared function returns a word; the Ccfg's negated default guard
        // (`default Skip`) is its complement, in the Lean shape
        // `!((b₁ && true) || false)`.
        assert!(
            guards.contains(&"(io_keep_playing(rounds)) != 0"),
            "{guards:?}"
        );
        assert!(
            guards
                .iter()
                .any(|g| g.starts_with("!(") && g.contains("(io_keep_playing(rounds)) != 0")),
            "{guards:?}"
        );

        // Without contracts the same calls are opaque, as for C imports.
        let nta = lower(&table, &env, &ContractTable::default()).unwrap();
        let ping = nta.templates.iter().find(|t| t.name == "Ping").unwrap();
        assert!(decl_text(&ping.declarations).contains("rounds = /* io.tally() */ 0;"));
    }

    /// A Pancake call whose value is discarded still runs, for its
    /// `assert`s, and the event function keeps its contract as a comment so
    /// a reader can see what the model is (and is not) assuming.
    #[test]
    fn effect_only_pancake_call_keeps_its_contract_as_a_comment() {
        let system = parse_system(
            "const ROUNDS: int = 5;\nProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;",
        )
        .unwrap();
        let mut program = parse_program(
            r#"
import "pingpong.pnk" as io;
evt bump: io.tally(1);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?x -> bump -> Skip; }
"#,
        )
        .unwrap();
        program.resolve_imports_as_written();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        };
        let foreign = pancake_module();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let env = eval(&table).expect("constants fold");
        let contracts = ContractTable::build(&table).unwrap();
        let nta = lower(&table, &env, &contracts).unwrap();
        let ping = nta.templates.iter().find(|t| t.name == "Ping").unwrap();
        let decls = decl_text(&ping.declarations);
        assert!(decls.contains("// io.tally(): Pancake call"), "{decls}");
        assert!(
            decls.contains("//   requires 0 <= r && r < ROUNDS"),
            "{decls}"
        );
        assert!(decls.contains("//   ensures retval == r + 1"), "{decls}");
        // The call itself still runs, for its assert — with the literal `1`
        // argument, not a substituted term.
        assert!(decls.contains("io_tally(1);"), "{decls}");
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
