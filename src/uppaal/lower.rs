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
//! - Ccfg edge → transition: the guard printed as is, the event as
//!   `(synchronisation, update)`; a silent edge is unlabelled and `hang`
//!   is an unlabelled self-loop

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;

use crate::ast::{
    ChannelDecl, ChannelKind, CommKind, Event, EvtDecl, Expr, ExprKind, Lit, PrimitiveType,
    Process, ProcessDecl, Program, ProtectionDomainDecl, Statement, Type, VarDecl,
};
use crate::eval::fold::ConstValue;
use crate::fir::{flatten_pd, Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::pass::const_eval::ConstEnv;
use crate::symtab::{Namespace, ProgramScope, SymbolTable};

use super::ir::{Location, Nta, Template, Transition};

/// Lower a validated Fiducia project to a UPPAAL NTA.
///
/// # Errors
///
/// If a protection domain with a program does not bind both mandatory
/// Microkit entry points (`microkit.init`, `microkit.notified`) — the same
/// conformance the C backend enforces.
pub fn lower(table: &SymbolTable<'_>, env: &ConstEnv) -> Result<Nta> {
    let system = table.system();
    let mut nta = Nta::default();
    let mut ch_template = lower_channel_template();
    let ch_instance = "ChannelAutogen".to_owned();

    // Pass 0: data-layer constants → global declarations, folded to
    // their values (guard expressions reference them by name).
    {
        for c in system.consts.iter() {
            match env.const_values.get(&c.name) {
                Some(ConstValue::Int(v)) => nta
                    .global_declarations
                    .push(format!("const int {} = {v};", c.name)),
                Some(ConstValue::Bool(b)) => nta
                    .global_declarations
                    .push(format!("const bool {} = {b};", c.name)),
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
        let template = lower_pd(pd, program, &system.chans)?;
        // Sanitize: avoid UPPAAL 5 reserved words as instance names.
        let instance = uppaal_safe_name(&pd.name);
        nta.instances
            .push(format!("{instance} = {}();", template.name));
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
                    nta.global_declarations.push(format!("chan {};", ch.name));
                }
                ChannelKind::AsyncUni | ChannelKind::AsyncBi => {
                    nta.global_declarations.push(format!("chan {}_c;", ch.name));
                    ch_b.declarations.push(format!("bool {}_c_rx;", ch.name));
                    ch_b.transitions.push(Transition {
                        source: id.clone(),
                        target: id.clone(),
                        guard: None,
                        sync: Some(format!("{}_c?", ch.name).to_owned()),
                        update: Some(format!("{}_c_rx := 1", ch.name).to_owned()),
                    });
                    nta.global_declarations.push(format!("chan c_{};", ch.name));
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
            nta.global_declarations.push(format!(
                "// TODO: buffered chan `{}` not yet translated",
                ch.name
            ));
        }
    }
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
) -> Result<Template> {
    let name = upper_camel(&pd.name);
    let mut declarations = Vec::new();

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
    let fmt_var = |v: &VarDecl| match &v.type_name {
        // Arrays declare without a scalar initialiser: `int buf[16];`.
        Type::Array { .. } => format!(
            "{} {}{};",
            uppaal_type(&v.type_name),
            v.var_name,
            array_suffix(&v.type_name)
        ),
        _ => format!(
            "{} {} = {};",
            uppaal_type(&v.type_name),
            v.var_name,
            uppaal_default(&v.type_name)
        ),
    };

    for v in vars {
        if seen_vars.insert(v.var_name.as_str()) {
            declarations.push(fmt_var(v));
        }
    }
    for proc in processes {
        for v in collect_proc_decls(&proc.body) {
            if seen_vars.insert(v.var_name.as_str()) {
                declarations.push(fmt_var(v));
            }
        }
    }

    // Computation events become template-local functions; transitions
    // that fire the event carry update label `name();` (see
    // `lower_event`). Body statements translate per `translate_stmt`.
    for ev in events {
        declarations.push(translate_event_function(ev));
    }

    // A PD with no processes (declared in the `.fis` without a `.fi`, or a
    // pure-mapping PD) has no entry points — emit a stub `Init` location so
    // the template still loads, and stop.
    if processes.is_empty() {
        let id = format!("{}_init", pd.name);
        return Ok(Template {
            name,
            declarations,
            locations: vec![Location {
                id: id.clone(),
                name: "Init".to_string(),
                committed: false,
            }],
            init: id,
            transitions: Vec::new(),
        });
    }

    let prog = program.expect("non-empty processes imply a program");
    let orchestration = flatten_pd(&pd.name, prog)?;
    let automaton = handler(&pd.name, &orchestration, channels);

    Ok(Template {
        name,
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
        declarations: Vec::new(),
        locations: vec![Location {
            id: init.clone(),
            name: "Init".to_string(),
            committed: false,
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
            committed: graph == Graph::Init,
        });
    }
    for e in &ccfg.edges {
        out.transitions.push(lower_edge(pd, graph, e, channels));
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

/// One Ccfg edge as a transition: guard as is; `hang` and silent edges
/// unlabelled.
fn lower_edge(
    pd: &str,
    graph: Graph,
    edge: &Edge,
    channels: &Namespace<'_, ChannelDecl>,
) -> Transition {
    let (sync, update) = match &edge.evt {
        None => (None, None),
        Some(Event::CPEvent { name, .. }) if name == HANG => (None, None),
        Some(evt) => lower_event(evt, channels),
    };
    Transition {
        source: location_id(pd, graph, edge.src),
        target: location_id(pd, graph, edge.target),
        guard: edge.guard.as_ref().map(translate_expr),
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

/// Translate one `Events:` declaration into a template-local UPPAAL
/// function. Pure assignments (`var = true|false;`) translate
/// directly; opaque statements (external calls, Decl statements)
/// land as comments inside the function body so the algebra still
/// records that the event fired but UPPAAL exhibits no semantic
/// effect.
fn translate_event_function(ev: &EvtDecl) -> String {
    let mut body = String::new();
    for stmt in &ev.body {
        body.push_str("    ");
        body.push_str(&translate_stmt(stmt));
        body.push('\n');
    }
    format!("void {}() {{\n{}}}", ev.name, body)
}

fn translate_stmt(s: &Statement) -> String {
    match s {
        Statement::Decl(d) => format!(
            "{} {}{};",
            uppaal_type(&d.type_name),
            d.var_name,
            array_suffix(&d.type_name)
        ),
        Statement::Assign(a) => format!("{} = {};", a.var_name, translate_expr(&a.rhs)),
        Statement::Call(c) => format!("// {}.{}();", c.alias, c.fn_name),
    }
}

fn translate_expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        ExprKind::Var(name) => name.clone(),
        ExprKind::Call(c) => format!("/* {}.{}() */ 0", c.alias, c.fn_name),
        ExprKind::Sizeof(_) => "/* sizeof */ 0".to_string(),
        ExprKind::Unary { op, operand } => {
            use crate::ast::UnaryOp;
            let sym = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
                UnaryOp::BitNot => "~",
            };
            format!("{sym}({})", translate_expr(operand))
        }
        ExprKind::Field { expr, field } => format!("({}).{}", translate_expr(expr), field),
        ExprKind::Binary { op, lhs, rhs } => {
            use crate::ast::BinaryOp;
            let sym = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Mod => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Ne => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::BitAnd => "&",
                BinaryOp::BitOr => "|",
                BinaryOp::BitXor => "^",
                BinaryOp::Shl => "<<",
                BinaryOp::Shr => ">>",
            };
            format!(
                "({}) {} ({})",
                translate_expr(lhs),
                sym,
                translate_expr(rhs)
            )
        }
    }
}

/// Map a Fiducia type to a UPPAAL scalar type. UPPAAL has only
/// `bool` and `int` (with optional ranges), so all integer widths
/// collapse to `int`.
fn uppaal_type(t: &Type) -> &'static str {
    match t {
        Type::Primitive(PrimitiveType::Bool) => "bool",
        Type::Primitive(_) | Type::Struct(_) => "int",
        // UPPAAL has arrays (`int a[N]`); the element type is the scalar here
        // and the `[N]` dimension is emitted on the declarator (`array_suffix`).
        Type::Array { elem, .. } => uppaal_type(elem),
    }
}

/// UPPAAL array dimension suffix for the declarator (`[N]`), or empty for a
/// scalar. `byte buf[16]` in Fiducia becomes `int buf[16];` in UPPAAL.
fn array_suffix(t: &Type) -> String {
    match t {
        Type::Array { size, .. } => format!("[{size}]"),
        _ => String::new(),
    }
}

/// Default initialiser for a Fiducia type when emitting a UPPAAL
/// global / template-local variable. `bool` → `false`; everything
/// else → `0`.
fn uppaal_default(t: &Type) -> &'static str {
    match t {
        Type::Primitive(PrimitiveType::Bool) => "false",
        _ => "0",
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

    use super::{handler, lower_pd, upper_camel, Automaton};
    use crate::ast::{Fiducia, PdProgram};
    use crate::fir::flatten_pd;
    use crate::foreign::ForeignModules;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::symtab::build as build_symtab;
    use crate::uppaal::ir::Transition;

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
        handler("pd", &orchestration, &table.system().chans)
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
            assert_eq!(l.committed, l.id.starts_with("pd_init_"), "{}", l.id);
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
        let template = lower_pd(peer, None, &table.system().chans).expect("stub");
        assert_eq!(template.locations.len(), 1);
        assert_eq!(template.locations[0].id, "peer_init");
        assert_eq!(template.locations[0].name, "Init");
        assert!(!template.locations[0].committed);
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
}
