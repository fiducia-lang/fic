//! The state machine: each PD's `ccfg::Orchestration` as `fic_run`, its
//! `init()` and `notified()` entries, and the expressions on its edges.
//!
//! ## Translation scheme
//!
//! | Ccfg | C |
//! |---|---|
//! | the `init` graph | `init()`: runs it to its exit, then on into the `notified` head |
//! | the `notified` graph | `fic_run(at)`: `for (;;) switch (at)`, one `case` per location |
//! | an edge `(ℓ, g, e, ℓ')`, `e` non-blocking | `if (g) { action; at = ℓ'; continue; }` |
//! | a blocking edge (`c?x`, `irq?N`) | ℓ is a *resume point*: `fic_run` parks (`fic_loc = ℓ; return;`), `notified(ch)` dispatches on `ch` and resumes at ℓ' |
//! | an exit | `at = head; continue;` — MK-Restart, a fresh invocation of `notified` |
//! | `c!e` | `microkit_notify(c)` inline (an async send never blocks) |
//! | `irq!N` | `microkit_irq_ack(irq_ch)` inline |
//! | `evt` | call to the generated `fic_evt_<name>()` |
//! | `hang` (`Div`) | `fic_hang()` — diagnostic print, then spin (Ω) |
//! | no edge enabled | `fic_hang()` (Wf3 exhaustiveness rules it out) |
//!
//! Run to completion: non-blocking edges are tried in edge order (an
//! unguarded one ends the chain), and only then does the machine park. A
//! guard is evaluated when its edge is tried, so one on a silent edge into a
//! resume point runs at park time. `default` is printed flattened,
//! `!((g₁ && true) || …)`, so a guard calling driver code may run more than
//! once per step.
//!
//! Types come from the typing context: globals from Γ, receive binders from
//! Σ(c), event carriers from the event signature; process-body declarations,
//! which the Ccfg does not carry, from their surface type.

use std::fmt::Write as _;

use crate::ast::{CExpr, Expr, ExprKind, IrqKind, Lit, Type};
use crate::ccfg::{Ccfg, Edge, LocationId, Orchestration, Step};
use crate::foreign::c::header::c_type;
use crate::rast::{self, ArrayLen, Comm, Event, ProcId, ProgramView, StructRef, TypeRef};
use crate::ty::context::TypingContext;
use crate::ty::Ty;

/// An edge's expression, written in `process`, as C.
fn edge_expr(names: ProgramView<'_>, process: ProcId, e: &rast::Expr) -> String {
    let sub = |e| edge_expr(names, process, e);
    match &e.kind {
        rast::ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        rast::ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        rast::ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        rast::ExprKind::Var(v) => names.var(process, *v).to_owned(),
        rast::ExprKind::Vaddr(m) => format!("({}).vaddr", names.program.mappings[*m].name),
        rast::ExprKind::Call { callee, args } => {
            let (_, name) = names.callee(callee);
            let args: Vec<String> = args.iter().map(sub).collect();
            format!("{name}({})", args.join(", "))
        }
        rast::ExprKind::Sizeof(t) => format!("sizeof({})", type_ref(names, t)),
        rast::ExprKind::Unary { op, operand } => format!("{}({})", op.symbol(), sub(operand)),
        rast::ExprKind::Field { base, name } => format!("({}).{name}", sub(base)),
        rast::ExprKind::Binary { op, lhs, rhs } => {
            format!("({}) {} ({})", sub(lhs), op.symbol(), sub(rhs))
        }
    }
}

/// A type as C, as [`c_type`] spells it.
fn type_ref(names: ProgramView<'_>, t: &TypeRef) -> String {
    match t {
        TypeRef::Prim(p) => c_type(&Type::Primitive(*p)),
        TypeRef::Struct(StructRef::System(id)) => {
            format!("struct {}", names.rast.structs[*id].name)
        }
        TypeRef::Struct(StructRef::Local(id)) => {
            format!("struct {}", names.program.structs[*id].name)
        }
        TypeRef::Array { elem, len } => {
            let len = match len {
                ArrayLen::Lit(n) => n.to_string(),
                ArrayLen::Const(id) => names.rast.consts[*id].name.clone(),
            };
            format!("{}[{len}]", type_ref(names, elem))
        }
    }
}

/// Which entry-point graph a location belongs to; the tag keeps the two
/// graphs' numbering (both head `0`, exit `1`) apart in one enum.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Graph {
    Init,
    Notified,
}

/// The enum member of a location.
pub(super) fn member(graph: Graph, l: LocationId) -> String {
    match graph {
        Graph::Init => format!("FIC_LOC_INIT_{}", l.0),
        Graph::Notified => format!("FIC_LOC_{}", l.0),
    }
}

/// Both graphs, in enum order.
pub(super) fn graphs(orchestration: &Orchestration) -> [(Graph, &Ccfg); 2] {
    [
        (Graph::Init, &orchestration.init),
        (Graph::Notified, &orchestration.notified),
    ]
}

/// A receive or IRQ await parks the machine; every other step runs inline.
fn step_blocks(step: &Step) -> bool {
    matches!(
        step,
        Step::Event(
            Event::Comm(Comm::Recv { .. })
                | Event::Irq {
                    kind: IrqKind::Await,
                    ..
                }
        )
    )
}

pub(super) fn blocks(edge: &Edge) -> bool {
    edge.evt.as_ref().is_some_and(step_blocks)
}

fn out_edges(ccfg: &Ccfg, l: LocationId) -> impl Iterator<Item = &Edge> {
    ccfg.edges.iter().filter(move |e| e.src == l)
}

/// The receive binders of a graph as `(channel, var)`, in edge order.
pub(super) fn binders<'a>(names: ProgramView<'a>, ccfg: &Ccfg) -> Vec<(&'a str, &'a str)> {
    ccfg.edges
        .iter()
        .filter_map(|e| match &e.evt {
            Some(Step::Event(Event::Comm(Comm::Recv { chan, binder, .. }))) => Some((
                names.chan(*chan),
                names.program.processes[e.process].locals[*binder]
                    .name
                    .as_str(),
            )),
            _ => None,
        })
        .collect()
}

/// `fic_run`: one `case` per location of both graphs; runs from `at` until
/// the machine parks at a resume point, hangs, or — never — falls out.
pub(super) fn run_fn(
    names: ProgramView<'_>,
    orchestration: &Orchestration,
    types: &TypingContext<'_>,
) -> String {
    let head = member(Graph::Notified, orchestration.notified.init);
    let mut out = String::from(
        "/* ── The machine: run from `at` until it parks at a resume point ── */\n\
         static void fic_run(enum fic_loc_t at) {\n    for (;;) {\n        switch (at) {\n",
    );
    for (graph, ccfg) in graphs(orchestration) {
        for l in ccfg.names.keys() {
            out.push_str(&run_case(names, graph, ccfg, *l, &head, types));
        }
    }
    out.push_str("        }\n    }\n}\n\n");
    out
}

/// The `case` of one location: its non-blocking out-edges in edge order,
/// then park (a blocking out-edge exists), hang (no edge enabled), or —
/// for an exit — back to the head (MK-Restart).
fn run_case(
    names: ProgramView<'_>,
    graph: Graph,
    ccfg: &Ccfg,
    l: LocationId,
    head: &str,
    types: &TypingContext<'_>,
) -> String {
    let mut out = format!(
        "        case {}: /* {} */\n",
        member(graph, l),
        ccfg.names[&l]
    );
    if ccfg.exits.contains(&l) {
        let _ = writeln!(out, "            at = {head}; continue;");
        return out;
    }

    let mut body = String::new();
    let mut reachable = true;
    let mut has_blocking = false;
    let mut ran = false;
    for edge in out_edges(ccfg, l) {
        if blocks(edge) {
            has_blocking = true;
            continue;
        }
        if !reachable {
            continue;
        }
        ran = true;
        let step = match &edge.evt {
            Some(Step::Hang) => "fic_hang();\nreturn;\n".to_string(),
            Some(Step::Event(event)) => format!(
                "{}at = {}; continue;\n",
                action(names, edge.process, event, types),
                member(graph, edge.target)
            ),
            None => format!("at = {}; continue;\n", member(graph, edge.target)),
        };
        if let Some(g) = &edge.guard {
            let g = edge_expr(names, edge.process, g);
            let _ = write!(body, "if ({g}) {{\n{}}}\n", indent(&step, 1));
        } else {
            body.push_str(&step);
            reachable = false;
        }
    }
    if reachable {
        if has_blocking {
            if ran {
                body.push_str("/* mixed location: park after the computation */\n");
            }
            let _ = writeln!(body, "fic_loc = {}; return;", member(graph, l));
        } else {
            body.push_str("fic_hang(); /* no edge enabled */\nreturn;\n");
        }
    }
    out.push_str(&indent(&body, 3));
    out
}

/// A non-blocking event written in `process`, as inline C.
fn action(
    names: ProgramView<'_>,
    process: ProcId,
    event: &Event,
    types: &TypingContext<'_>,
) -> String {
    match event {
        Event::Comp {
            event, carriers, ..
        } => {
            let args: Vec<&str> = carriers.iter().map(|c| names.var(process, *c)).collect();
            format!(
                "fic_evt_{}({});\n",
                names.program.events[*event].name,
                args.join(", ")
            )
        }
        Event::Comm(Comm::Send { chan, expr, .. }) => {
            let channel = names.chan(*chan);
            // A scalar channel traces the sent value; a struct payload
            // is not copied into the ring and cannot be traced as a scalar.
            let val = if is_scalar(types.chan_ty(channel)) {
                format!("(uint64_t)({})", edge_expr(names, process, expr))
            } else {
                "0".to_string()
            };
            format!(
                "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                 microkit_notify((microkit_channel){channel});\n"
            )
        }
        Event::Irq {
            irq,
            kind: IrqKind::Ack,
        } => format!(
            "fic_trace(FIC_EV_IRQ_ACK, irq_ch, {irq});\n\
             microkit_irq_ack((microkit_channel)irq_ch);\n"
        ),
        Event::Comm(Comm::Recv { .. })
        | Event::Irq {
            kind: IrqKind::Await,
            ..
        } => unreachable!("a blocking event is dispatched, not run"),
    }
}

/// Σ(c) is a scalar (a bare notification, or a scalar payload).
fn is_scalar(ty: Option<&Ty>) -> bool {
    matches!(ty, Some(Ty::Prim(_) | Ty::AddrIn(_)))
}

/// Render `void init(void)`: run the `init` graph; its exit continues into
/// the `notified` head, where the machine parks for the first message. With
/// Pancake imports, `cml_main()` runs first — no export may precede it.
pub(super) fn init_entry(pd: &str, orchestration: &Orchestration, pancake: bool) -> String {
    let setup = if pancake {
        "    cml_heap = fic_pnk_mem;\n\
         \x20   cml_stack = fic_pnk_mem + FIC_PNK_HEAP_WORDS;\n\
         \x20   cml_stackend = fic_pnk_mem + FIC_PNK_HEAP_WORDS + FIC_PNK_STACK_WORDS;\n\
         \x20   cml_main();\n"
    } else {
        ""
    };
    format!(
        "void init(void) {{\n    microkit_dbg_puts(\"{pd}: init\\n\");\n{setup}    fic_run({});\n}}\n",
        member(Graph::Init, orchestration.init.init)
    )
}

/// Render `void notified(microkit_channel ch)`: dispatch on the resume
/// point, try each blocking edge in order, fall through to the drop policy.
pub(super) fn notified_entry(
    names: ProgramView<'_>,
    ccfg: &Ccfg,
    types: &TypingContext<'_>,
) -> String {
    let mut out = String::from("void notified(microkit_channel ch) {\n    switch (fic_loc) {\n");
    for (l, name) in &ccfg.names {
        let arms: Vec<&Edge> = out_edges(ccfg, *l).filter(|e| blocks(e)).collect();
        if arms.is_empty() {
            continue;
        }
        let _ = writeln!(
            out,
            "    case {}: /* {name} */",
            member(Graph::Notified, *l)
        );
        for edge in arms {
            let (test, bind) = match edge.evt.as_ref().expect("a blocking edge has an event") {
                Step::Event(Event::Comm(Comm::Recv { chan, binder, .. })) => {
                    let channel = names.chan(*chan);
                    let var = &names.program.processes[edge.process].locals[*binder].name;
                    let bind = if is_scalar(types.chan_ty(channel)) {
                        format!(
                            "{var} = 0; /* unbuffered channel: no payload */\n\
                             fic_trace(FIC_EV_RECV, {channel}, {var});\n"
                        )
                    } else {
                        // The binder is a struct living in the shared region,
                        // not copied out of the ring. Trace the event only.
                        format!(
                            "/* payload transport pending: {var} aliases the shared {channel} payload */\n\
                             fic_trace(FIC_EV_RECV, {channel}, 0);\n"
                        )
                    };
                    (format!("ch == (microkit_channel){channel}"), bind)
                }
                Step::Event(Event::Irq { irq, .. }) => (
                    "ch == (microkit_channel)irq_ch".to_string(),
                    format!("fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, {irq});\n"),
                ),
                _ => unreachable!("blocks() selected a receive or an await"),
            };
            let test = match &edge.guard {
                Some(g) => format!("{test} && ({})", edge_expr(names, edge.process, g)),
                None => test,
            };
            let _ = writeln!(out, "        if ({test}) {{");
            out.push_str(&indent(&bind, 3));
            let _ = writeln!(
                out,
                "            fic_run({}); return;\n        }}",
                member(Graph::Notified, edge.target)
            );
        }
        out.push_str("        break;\n");
    }
    out.push_str("    default:\n        break;\n    }\n    fic_drop(ch);\n}\n");
    out
}

// ============================================================================
// Expression printers
// ============================================================================

/// Render a call expression: the import alias is a Fiducia namespace,
/// the C symbol is the bare function name.
pub(super) fn c_call(c: &CExpr) -> String {
    let args = c.args.iter().map(c_expr).collect::<Vec<_>>().join(", ");
    format!("{}({args})", c.fn_name)
}

/// Render a Fiducia expression as C, whose operators fic spells alike; every
/// binary node is parenthesised (structure-faithful, like the XTA
/// printer) so C precedence can never disagree with the parse.
pub(super) fn c_expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        ExprKind::Var(name) => name.clone(),
        ExprKind::Call(c) => c_call(c),
        ExprKind::Sizeof(t) => format!("sizeof({})", c_type(t)),
        ExprKind::Unary { op, operand } => format!("{}({})", op.symbol(), c_expr(operand)),
        ExprKind::Field { expr, field } => format!("({}).{field}", c_expr(expr)),
        ExprKind::Binary { op, lhs, rhs } => {
            format!("({}) {} ({})", c_expr(lhs), op.symbol(), c_expr(rhs))
        }
    }
}

/// Indent every line of `code` by `level` four-space steps.
pub(super) fn indent(code: &str, level: usize) -> String {
    let pad = "    ".repeat(level);
    let mut out = String::new();
    for line in code.lines() {
        if line.is_empty() {
            out.push('\n');
        } else {
            out.push_str(&pad);
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}
