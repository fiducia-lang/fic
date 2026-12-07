//! The state machine: each PD's `ccfg::Orchestration` as `fic_run`, its
//! `init()`, `notified()` and `protected()` entries, and the expressions on
//! its edges.
//!
//! ## Translation scheme
//!
//! | Ccfg | C |
//! |---|---|
//! | the `init` graph | `init()`: runs it to its exit |
//! | the `notified` graph | `fic_run(at)`: `for (;;) switch (at)`, one `case` per location |
//! | an edge `(ℓ, g, e, ℓ')`, `e` non-blocking | `if (g) { action; at = ℓ'; continue; }` |
//! | a take (`ccfg/ready.rs`: a receive whose guard saw its ring ready) | non-blocking: `fi_recv` inline, which finds the value |
//! | a blocking edge (`c?x` or `c?`, `irq?N`) | ℓ is a *resume point*: `fic_run` parks (`fic_loc = ℓ; return;`), `notified(ch)` dispatches on `ch` and resumes at ℓ' |
//! | an exit | `fic_loc = head; return;`: back to the kernel, which invokes `notified` for the next message; `protected`'s returns, leaving `notified`'s resume point as it was |
//! | a `notified` head that does not only receive | `notified(ch)` runs it first, from the head |
//! | `c!e` or `c!` | `fic_notify(c)` unbuffered, `fi_send(c, …)` buffered (an async send never blocks); on a `Sync` channel `microkit_ppcall`, which waits for the receiver's `protected()` |
//! | the `protected` head (`c?` on a `Sync` channel) | `protected(ch, msginfo)` dispatches on `ch`, runs to the exit, and returns an empty reply |
//! | `irq!N` | `microkit_irq_ack(irq)` inline |
//! | `evt` | call to the generated `evt_<name>()` |
//! | `hang` (`Div`) | `fic_hang()` — diagnostic print, then spin (Ω) |
//! | no edge enabled | `fic_hang()` (Wf3 exhaustiveness rules it out) |
//!
//! Run to completion: non-blocking edges are tried in edge order (an
//! unguarded one ends the chain), and only then does the machine park. A
//! guard is evaluated when its edge is tried, so one on a silent edge into a
//! resume point runs at park time. `default` is printed flattened,
//! `!((g₁ && true) || …)`, so a guard calling driver code may run more than
//! once per step. `c.ready` is the exception: a location reads each ring its
//! steps' guards test once, into a local, so those guards see one state of
//! the rings, as the model's do. In the guard of a receive the PD waits on,
//! `c.ready` is tested where the receive is, and asks (`ring.rs`).
//!
//! Types are `tast`'s: each variable's on its declaration, a receive binder's its
//! channel's payload.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::ast::{ChannelKind, IrqKind, Lit};
use crate::base::{BodyVarId, ChanId, IdVec, ProcId};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location as LocationId};
use crate::ccfg::ready::reads;
use crate::ccfg::system::Orchestration;
use crate::ccfg::Ring;
use crate::tast::{self, BodyVar, Comm, Event, Ty};

use super::dbg::message;
use super::names::CView;
use super::{message, ring};
use crate::foreign::c::header::c_ty;

/// `text` as a C string literal.
pub(super) fn c_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '?' => out.push_str("\\?"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// How `c.ready` reads its ring where an expression stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    /// Nothing waits on the answer: a look (`fi_ready`).
    Look,
    /// The guard of a receive the PD waits on: an empty ring is asked on, so
    /// the next send wakes the PD (`fi_ready_or_ask`).
    Ask,
    /// The guard of a step: what its location saw when the machine came
    /// there, one look for all its guards.
    Seen,
}

/// An expression in a body whose variables are `body_vars`, as C. Every binary
/// node is parenthesised, so C precedence cannot disagree with the parse; a
/// call is the bare function name. `c.ready` only looks.
pub(super) fn c_expr<'a>(
    names: CView<'a>,
    body_vars: &'a IdVec<BodyVarId, BodyVar>,
    e: &'a tast::Expr,
) -> String {
    c_expr_as(names, body_vars, e, Reads::Look)
}

/// [`c_expr`], with `c.ready` read as `reads` says.
fn c_expr_as<'a>(
    names: CView<'a>,
    body_vars: &'a IdVec<BodyVarId, BodyVar>,
    e: &'a tast::Expr,
    reads: Reads,
) -> String {
    let sub = |e| c_expr_as(names, body_vars, e, reads);
    match &e.kind {
        tast::ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
        tast::ExprKind::Lit(Lit::Int(n)) => n.to_string(),
        tast::ExprKind::Lit(Lit::Hex(n)) => format!("{n:#x}"),
        tast::ExprKind::Var(v) => names.c_var(body_vars, *v).into_owned(),
        // The unit defines `m_vaddr` with the address the layout chose.
        tast::ExprKind::Vaddr(m) => names.c_mapping(&names.tenv.mappings[*m], "vaddr"),
        // Known only at load time: the patched `m_paddr`.
        tast::ExprKind::Paddr(m) => names.c_mapping(&names.tenv.mappings[*m], "paddr"),
        tast::ExprKind::Ready(c) => ring::ready(names, *c, reads),
        tast::ExprKind::Call(call) => {
            let args: Vec<String> = call.args.iter().map(sub).collect();
            format!("{}({})", names.tenv.ffis[call.callee].name, args.join(", "))
        }
        tast::ExprKind::Sizeof { ty, .. } => format!("sizeof({})", c_ty(names.view.tenv, ty)),
        tast::ExprKind::Cast { expr, ty } => {
            format!("(({})({}))", c_ty(names.view.tenv, ty), sub(expr))
        }
        tast::ExprKind::Unary { op, operand } => format!("{}({})", op.symbol(), sub(operand)),
        tast::ExprKind::Field { base, field, .. } => {
            format!("({}).{}", sub(base), names.field(&base.ty, *field).name)
        }
        tast::ExprKind::Binary { op, lhs, rhs } => {
            format!("({}) {} ({})", sub(lhs), op.symbol(), sub(rhs))
        }
    }
}

/// `alias.f(args)` as C: the function's own name.
pub(super) fn c_call<'a>(
    names: CView<'a>,
    body_vars: &'a IdVec<BodyVarId, BodyVar>,
    call: &'a tast::Call,
) -> String {
    let name = &names.tenv.ffis[call.callee].name;
    let args: Vec<String> = call
        .args
        .iter()
        .map(|a| c_expr(names, body_vars, a))
        .collect();
    format!("{name}({})", args.join(", "))
}

/// An expression on an edge written in `process`, as C.
fn edge_expr<'a>(names: CView<'a>, process: ProcId, e: &'a tast::Expr) -> String {
    c_expr(names, &names.body().processes[process].body_vars, e)
}

/// The guard of a receive the PD waits on, written in `process`, as C:
/// a `c.ready` in it asks.
fn wait_guard<'a>(names: CView<'a>, process: ProcId, g: &'a tast::Expr) -> String {
    let body_vars = &names.body().processes[process].body_vars;
    c_expr_as(names, body_vars, g, Reads::Ask)
}

/// The guard of a step written in `process`, as C: a `c.ready` in it is
/// what the step's location saw (`run_case`).
fn step_guard<'a>(names: CView<'a>, process: ProcId, g: &'a tast::Expr) -> String {
    let body_vars = &names.body().processes[process].body_vars;
    c_expr_as(names, body_vars, g, Reads::Seen)
}

/// Which entry-point graph a location belongs to; the tag keeps the
/// graphs' numbering (each head `0`, exit `1`) apart in one enum.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Graph {
    Init,
    Notified,
    Protected,
}

/// The enum member of a location.
pub(super) fn member(graph: Graph, l: LocationId) -> String {
    match graph {
        Graph::Init => format!("FIC_LOC_INIT_{}", l.0),
        Graph::Notified => format!("FIC_LOC_{}", l.0),
        Graph::Protected => format!("FIC_LOC_PROT_{}", l.0),
    }
}

/// Every bound graph, in enum order.
pub(super) fn graphs(orchestration: &Orchestration) -> Vec<(Graph, &Ccfg)> {
    let mut graphs = vec![
        (Graph::Init, &orchestration.init),
        (Graph::Notified, &orchestration.notified),
    ];
    if let Some(protected) = &orchestration.protected {
        graphs.push((Graph::Protected, protected));
    }
    graphs
}

/// The receive binders of a graph as `(channel, binder)`, in edge order.
pub(super) fn binders<'a>(names: CView<'a>, ccfg: &Ccfg) -> Vec<(&'a str, &'a BodyVar)> {
    ccfg.edges
        .iter()
        .filter_map(|e| match &e.label {
            Some(Label::Event(Event::Comm(Comm::Recv {
                chan,
                binder: Some(binder),
                ..
            }))) => Some((
                names.view.chan(*chan).name.as_str(),
                &names.view.body().processes[e.process].body_vars[*binder],
            )),
            _ => None,
        })
        .collect()
}

/// `fic_run`: one `case` per location of both graphs; runs from `at` until
/// the machine parks at a resume point, hangs, or — never — falls out.
pub(super) fn run_fn(names: CView<'_>, orchestration: &Orchestration) -> String {
    let head = member(Graph::Notified, orchestration.notified.init);
    let mut out = String::from(
        "/* ── The machine: run from `at` until it parks at a resume point ── */\n\
         static void fic_run(enum fic_loc_t at) {\n    for (;;) {\n        switch (at) {\n",
    );
    for (graph, ccfg) in graphs(orchestration) {
        for l in ccfg.names.keys() {
            out.push_str(&run_case(names, graph, ccfg, *l, &head));
        }
    }
    out.push_str("        }\n    }\n}\n\n");
    out
}

/// The `case` of one location: its non-blocking out-edges in edge order,
/// then park (a blocking out-edge exists), hang (no edge enabled), or —
/// for an exit — return, resuming at the `notified` head.
///
/// A ring the guards of its steps test is read once, first: a sender may
/// fill it between two tests, and guards that are exclusive and exhaustive
/// of one state could then all fail.
fn run_case(names: CView<'_>, graph: Graph, ccfg: &Ccfg, l: LocationId, head: &str) -> String {
    let mut out = format!(
        "        case {}: /* {} */\n",
        member(graph, l),
        ccfg.names[&l]
    );
    if ccfg.exits.contains(&l) {
        if graph == Graph::Protected {
            out.push_str("            return;\n");
        } else {
            let _ = writeln!(out, "            fic_loc = {head}; return;");
        }
        return out;
    }

    let mut seen = BTreeSet::new();
    for g in ccfg
        .out_edges(l)
        .filter(|e| !e.blocks())
        .filter_map(|e| e.guard.as_ref())
    {
        reads(g, &mut seen);
    }
    let mut body = String::new();
    for c in &seen {
        let _ = writeln!(
            body,
            "bool {} = {};",
            ring::ready(names, *c, Reads::Seen),
            ring::ready(names, *c, Reads::Look)
        );
    }
    let mut reachable = true;
    let mut has_blocking = false;
    let mut ran = false;
    for edge in ccfg.out_edges(l) {
        if edge.blocks() {
            has_blocking = true;
            continue;
        }
        if !reachable {
            continue;
        }
        ran = true;
        let step = match &edge.label {
            Some(Label::Hang) => "fic_hang();\nreturn;\n".to_string(),
            Some(Label::Event(event)) => format!(
                "{}at = {}; continue;\n",
                action(names, edge.process, event),
                member(graph, edge.target)
            ),
            None => format!("at = {}; continue;\n", member(graph, edge.target)),
        };
        if let Some(g) = &edge.guard {
            let g = step_guard(names, edge.process, g);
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
            if graph == Graph::Protected {
                // Back at the head: the call is answered; `notified`'s
                // resume point stays where it was.
                body.push_str("return;\n");
            } else {
                let _ = writeln!(body, "fic_loc = {}; return;", member(graph, l));
            }
        } else {
            body.push_str("fic_hang(); /* no edge enabled */\nreturn;\n");
        }
    }
    // A declaration cannot follow a label: the case is a block.
    if !seen.is_empty() {
        body = format!("{{\n{}}}\n", indent(&body, 1));
    }
    out.push_str(&indent(&body, 3));
    out
}

/// A non-blocking event written in `process`, as inline C.
fn action(names: CView<'_>, process: ProcId, event: &Event) -> String {
    match event {
        Event::Comp {
            event, carriers, ..
        } => {
            let args: Vec<_> = carriers
                .iter()
                .map(|c| names.c_proc_var(process, *c))
                .collect();
            format!(
                "{}({});\n",
                names
                    .spelling
                    .event(&names.view.body().events[*event].sig.name),
                args.join(", ")
            )
        }
        Event::Comm(Comm::Send { chan, expr, .. }) => {
            let channel = names.c_chan(*chan);
            let payload = names.view.chan(*chan).payload.as_ref();
            if let (Some(ty), Some(e), Some(ring)) = (payload, expr, ring::of(names, *chan)) {
                let val = edge_expr(names, process, e);
                return ring::send(names, *chan, ring, ty, &val, is_scalar(ty));
            }
            // A scalar payload traces the sent value.
            let val = match expr {
                Some(e) if payload.is_some_and(is_scalar) => {
                    format!("(uint64_t)({})", edge_expr(names, process, e))
                }
                _ => "0".to_string(),
            };
            if let (Some(ty), Some(e), Some(m)) = (payload, expr, message::of(names, *chan)) {
                let val = edge_expr(names, process, e);
                return message::send(names, *chan, m, ty, &val, is_scalar(ty));
            }
            if names.view.chan(*chan).kind == ChannelKind::SyncUni {
                return format!(
                    "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                     microkit_ppcall((microkit_channel){channel}, microkit_msginfo_new(0, 0));\n"
                );
            }
            format!(
                "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                 fic_notify({channel});\n"
            )
        }
        Event::Irq {
            irq,
            kind: IrqKind::Ack,
        } => format!(
            "fic_trace(FIC_EV_IRQ_ACK, irq, {irq});\n\
             microkit_irq_ack((microkit_channel)irq);\n"
        ),
        // A take: its guard saw the ring ready, and only this PD empties it.
        Event::Comm(Comm::Recv { chan, binder, .. }) => {
            let ring = ring::of(names, *chan).expect("a take is on a ring");
            let (test, bind) = ring_recv(names, process, *chan, *binder, ring);
            format!("if (!{test}) {{\n    fic_hang(); /* a take found its ring empty */\n    return;\n}}\n{bind}")
        }
        Event::Irq {
            kind: IrqKind::Await,
            ..
        } => unreachable!("a blocking event is dispatched, not run"),
    }
}

/// A receive on ring `chan` written in `process`: its test, which takes the
/// value, and its trace.
fn ring_recv(
    names: CView<'_>,
    process: ProcId,
    chan: ChanId,
    binder: Option<BodyVarId>,
    ring: &Ring,
) -> (String, String) {
    let channel = names.c_chan(chan);
    let var = binder.map(|b| &names.view.body().processes[process].body_vars[b]);
    let name = var.map(|v| names.c_body_var(v));
    let seen = match var {
        Some(v) if is_scalar(&v.ty) => format!("(uint64_t){}", names.c_body_var(v)),
        _ => "0".to_string(),
    };
    let bind = format!("fic_trace(FIC_EV_RECV, {channel}, {seen});\n");
    (ring::recv(names, chan, ring, name.as_deref()), bind)
}

/// Σ(c) is a scalar (a bare notification, or a scalar payload).
fn is_scalar(ty: &Ty) -> bool {
    matches!(ty, Ty::Prim(_) | Ty::Addr(_))
}

/// Render `void init(void)`: run the `init` graph; its exit leaves the
/// machine at the `notified` head for the first message. With
/// Pancake imports, `cml_main()` runs first — no export may precede it.
pub(super) fn init_entry(orchestration: &Orchestration, pancake: bool) -> String {
    let setup = if pancake {
        "    cml_heap = fic_pnk_mem;\n\
         \x20   cml_stack = fic_pnk_mem + FIC_PNK_HEAP_WORDS;\n\
         \x20   cml_stackend = fic_pnk_mem + FIC_PNK_HEAP_WORDS + FIC_PNK_STACK_WORDS;\n\
         \x20   cml_main();\n"
    } else {
        ""
    };
    format!(
        "void init(void) {{\n    {}\n{setup}    fic_run({});\n}}\n",
        message("init"),
        member(Graph::Init, orchestration.init.init)
    )
}

/// Render `void notified(microkit_channel ch)`: dispatch on the resume
/// point, try each blocking edge in order, fall through to the drop policy.
///
/// A program that receives on a buffered channel gets the draining form: a
/// buffered receive tests the ring, not the notification, so the dispatch
/// repeats until no edge fires (see `ring.rs`). The notification stays until
/// an arm takes it, so a buffered arm that fires first does not lose it; one
/// that no arm took is dropped, which a debug build reports (`fic_drop`).
///
/// A head with a step that is not a receive runs first, from the head: with
/// no receive at all, that is the whole invocation.
pub(super) fn notified_entry(names: CView<'_>, ccfg: &Ccfg) -> String {
    let head = member(Graph::Notified, ccfg.init);
    let receives = ccfg.out_edges(ccfg.init).any(Edge::blocks);
    let start = if !ccfg.out_edges(ccfg.init).any(|e| !e.blocks()) {
        String::new()
    } else if receives {
        format!("    if (fic_loc == {head}) {{\n        fic_run({head});\n    }}\n")
    } else {
        format!(
            "    if (fic_loc == {head}) {{\n        fic_run({head});\n        return;\n    }}\n"
        )
    };
    let drain = ccfg.edges.iter().any(|e| {
        matches!(&e.label, Some(Label::Event(Event::Comm(Comm::Recv { chan, .. })))
            if ring::of(names, *chan).is_some())
    });
    let ev = if drain { "fic_ev" } else { "ch" };
    // The draining form's arm for the notification takes it.
    let taken = if drain {
        "fic_ev = (microkit_channel)-1;\n"
    } else {
        ""
    };
    let mut sw = String::from("switch (fic_loc) {\n");
    for (l, name) in &ccfg.names {
        let arms: Vec<&Edge> = ccfg.out_edges(*l).filter(|e| e.blocks()).collect();
        if arms.is_empty() {
            continue;
        }
        let _ = writeln!(sw, "case {}: /* {name} */", member(Graph::Notified, *l));
        for edge in arms {
            let (test, bind) = match edge.label.as_ref().expect("a blocking edge has a label") {
                Label::Event(Event::Comm(Comm::Recv { chan, binder, .. })) => {
                    let channel = names.c_chan(*chan);
                    if let Some(ring) = ring::of(names, *chan) {
                        ring_recv(names, edge.process, *chan, *binder, ring)
                    } else {
                        let trace = format!("fic_trace(FIC_EV_RECV, {channel}, 0);\n");
                        // An unbuffered channel carries no value.
                        (
                            format!("{ev} == (microkit_channel){channel}"),
                            format!("{taken}{trace}"),
                        )
                    }
                }
                Label::Event(Event::Irq { irq, .. }) => (
                    format!("{ev} == (microkit_channel)irq"),
                    format!("{taken}fic_trace(FIC_EV_IRQ_AWAIT, irq, {irq});\n"),
                ),
                _ => unreachable!("blocks() selected a receive or an await"),
            };
            // The guard first: a buffered receive's test takes the value.
            let test = match &edge.guard {
                Some(g) => format!("({}) && {test}", wait_guard(names, edge.process, g)),
                None => test,
            };
            let _ = writeln!(sw, "    if ({test}) {{");
            sw.push_str(&indent(&bind, 2));
            let target = member(Graph::Notified, edge.target);
            if drain {
                let _ = writeln!(
                    sw,
                    "        fic_more = true;\n        fic_run({target});\n        break;\n    }}"
                );
            } else {
                let _ = writeln!(sw, "        fic_run({target}); return;\n    }}");
            }
        }
        sw.push_str("    break;\n");
    }
    sw.push_str("default:\n    break;\n}\n");
    if !drain {
        return format!(
            "void notified(microkit_channel ch) {{\n{start}{}    fic_drop(ch);\n}}\n",
            indent(&sw, 1)
        );
    }
    draining(names, &start, &sw)
}

/// The draining form of `notified`: `dispatch` again until no arm fires,
/// then the drop policy.
fn draining(names: CView<'_>, start: &str, dispatch: &str) -> String {
    let mine = ring::receives(names)
        .iter()
        .map(|c| format!("ch == (microkit_channel){c}"))
        .collect::<Vec<_>>()
        .join(" || ");
    format!(
        "void notified(microkit_channel ch) {{\n\
         {start}\
         \x20   bool fic_more;\n\
         \x20   microkit_channel fic_ev = ch; /* the notification, until an arm takes it */\n\
         \x20   do {{\n\
         \x20       fic_more = false;\n\
         {}\
         \x20   }} while (fic_more);\n\
         #ifdef FIC_DEBUG\n\
         \x20   /* Not taken: dropped, unless a ring's, whose value waits there. */\n\
         \x20   if (fic_ev != (microkit_channel)-1 && !({mine})) {{\n\
         \x20       fic_drop(ch);\n\
         \x20   }}\n\
         #endif\n\
         }}\n",
        indent(dispatch, 2)
    )
}

/// Render `microkit_msginfo protected(microkit_channel ch, microkit_msginfo
/// msginfo)`: each head edge receives one `Sync` channel (`wfcheck`'s
/// `protected`), so dispatch on `ch` and run that edge's target to the
/// exit, where `fic_run` returns. The reply is empty (#625).
pub(super) fn protected_entry(names: CView<'_>, ccfg: &Ccfg) -> String {
    let mut arms = String::new();
    for edge in ccfg.out_edges(ccfg.init) {
        let Some(Label::Event(Event::Comm(Comm::Recv { chan, binder, .. }))) = &edge.label else {
            unreachable!("wfcheck: the protected head is Sync receives");
        };
        let channel = names.c_chan(*chan);
        let take = message::of(names, *chan).map_or_else(String::new, |m| {
            let var = binder
                .map(|b| names.c_body_var(&names.view.body().processes[edge.process].body_vars[b]));
            message::recv(m, var.as_deref())
        });
        let _ = writeln!(
            arms,
            "    if (ch == (microkit_channel){channel}) {{\n\
             {}\
             \x20       fic_trace(FIC_EV_RECV, {channel}, 0);\n\
             \x20       fic_run({});\n\
             \x20       return microkit_msginfo_new(0, 0);\n\
             \x20   }}",
            indent(&take, 2),
            member(Graph::Protected, edge.target)
        );
    }
    format!(
        "microkit_msginfo protected(microkit_channel ch, microkit_msginfo msginfo) {{\n\
         \x20   (void)msginfo;\n\
         {arms}\
         \x20   fic_drop(ch);\n\
         \x20   return microkit_msginfo_new(0, 0);\n\
         }}\n"
    )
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
