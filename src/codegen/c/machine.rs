//! The state machine: each PD's `fir::Orchestration` as `fic_run`, its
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

use crate::ast::{CExpr, CommKind, Event, Expr, ExprKind, IrqKind, Lit};
use crate::fir::{Ccfg, Edge, LocationId, Orchestration, HANG};
use crate::foreign::c::header::c_type;
use crate::ty::context::TypingContext;
use crate::ty::Ty;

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

/// Does this event block the run-to-completion step? A receive or IRQ
/// await parks the machine; everything else renders inline.
fn event_blocks(event: &Event) -> bool {
    matches!(
        event,
        Event::CMEvent {
            kind: CommKind::Recv { .. },
            ..
        } | Event::IEVENT {
            kind: IrqKind::Await,
            ..
        }
    )
}

pub(super) fn blocks(edge: &Edge) -> bool {
    edge.evt.as_ref().is_some_and(event_blocks)
}

fn out_edges(ccfg: &Ccfg, l: LocationId) -> impl Iterator<Item = &Edge> {
    ccfg.edges.iter().filter(move |e| e.src == l)
}

/// The receive binders of a graph as `(channel, var)`, in edge order.
pub(super) fn binders(ccfg: &Ccfg) -> Vec<(&str, &str)> {
    ccfg.edges
        .iter()
        .filter_map(|e| match &e.evt {
            Some(Event::CMEvent {
                channel,
                kind: CommKind::Recv { var },
                ..
            }) => Some((channel.as_str(), var.as_str())),
            _ => None,
        })
        .collect()
}

/// `fic_run`: one `case` per location of both graphs; runs from `at` until
/// the machine parks at a resume point, hangs, or — never — falls out.
pub(super) fn run_fn(orchestration: &Orchestration, types: &TypingContext<'_>) -> String {
    let head = member(Graph::Notified, orchestration.notified.init);
    let mut out = String::from(
        "/* ── The machine: run from `at` until it parks at a resume point ── */\n\
         static void fic_run(enum fic_loc_t at) {\n    for (;;) {\n        switch (at) {\n",
    );
    for (graph, ccfg) in graphs(orchestration) {
        for l in ccfg.names.keys() {
            out.push_str(&run_case(graph, ccfg, *l, &head, types));
        }
    }
    out.push_str("        }\n    }\n}\n\n");
    out
}

/// The `case` of one location: its non-blocking out-edges in edge order,
/// then park (a blocking out-edge exists), hang (no edge enabled), or —
/// for an exit — back to the head (MK-Restart).
fn run_case(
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
            Some(Event::CPEvent { name, .. }) if name == HANG => {
                "fic_hang();\nreturn;\n".to_string()
            }
            evt => format!(
                "{}at = {}; continue;\n",
                evt.as_ref().map(|e| action(e, types)).unwrap_or_default(),
                member(graph, edge.target)
            ),
        };
        if let Some(g) = &edge.guard {
            let _ = write!(body, "if ({}) {{\n{}}}\n", c_expr(g), indent(&step, 1));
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

/// The inline C for a non-blocking event.
fn action(event: &Event, types: &TypingContext<'_>) -> String {
    match event {
        Event::CMEvent {
            channel,
            kind: CommKind::Send { expr },
            ..
        } => {
            // A scalar channel traces the sent value; a struct payload
            // is not copied into the ring and cannot be traced as a scalar.
            let val = if is_scalar(types.chan_ty(channel)) {
                format!("(uint64_t)({})", c_expr(expr))
            } else {
                "0".to_string()
            };
            format!(
                "fic_trace(FIC_EV_SEND, {channel}, {val});\n\
                 microkit_notify((microkit_channel){channel});\n"
            )
        }
        Event::IEVENT {
            irq,
            kind: IrqKind::Ack,
        } => format!(
            "fic_trace(FIC_EV_IRQ_ACK, irq_ch, {irq});\n\
             microkit_irq_ack((microkit_channel)irq_ch);\n"
        ),
        Event::CPEvent { name, carriers, .. } => {
            format!("fic_evt_{name}({});\n", carriers.join(", "))
        }
        Event::CMEvent {
            kind: CommKind::Recv { .. },
            ..
        }
        | Event::IEVENT {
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
pub(super) fn notified_entry(ccfg: &Ccfg, types: &TypingContext<'_>) -> String {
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
                Event::CMEvent {
                    channel,
                    kind: CommKind::Recv { var },
                    ..
                } => {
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
                Event::IEVENT { irq, .. } => (
                    "ch == (microkit_channel)irq_ch".to_string(),
                    format!("fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, {irq});\n"),
                ),
                _ => unreachable!("blocks() selected a receive or an await"),
            };
            let test = match &edge.guard {
                Some(g) => format!("{test} && ({})", c_expr(g)),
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

#[cfg(test)]
mod tests {
    use crate::codegen::c::testing::*;

    #[test]
    fn forwarder_machine() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");

        // Every location of both graphs is an enum member, named.
        assert!(c.contains("FIC_LOC_INIT_0, /* Init */"));
        assert!(c.contains("FIC_LOC_0, /* Notified */"));
        assert!(c.contains("FIC_LOC_2, /* L2 */"));
        assert!(!c.contains("FIC_LOC_DONE"));
        // The head parks; the receive is dispatched and resumes after it.
        assert!(run_case_of(c, "FIC_LOC_0").contains("fic_loc = FIC_LOC_0; return;"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(dispatch.contains("fic_run(FIC_LOC_2); return;"));
        // The send runs inline, then the exit.
        let l2 = run_case_of(c, "FIC_LOC_2");
        assert!(l2.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(l2.contains("at = FIC_LOC_1; continue;"));
        // Σ(o2d) is a byte for a bare notification.
        assert!(c.contains("static uint8_t pkt; /* receive binder on o2d */"));
        // init runs its graph.
        assert!(c.contains("void init(void)"));
        assert!(c.contains("fic_run(FIC_LOC_INIT_0);"));
        // Channel ids are loader-patched globals.
        assert!(c.contains("uint64_t o2d; /* channel id */"));
        assert!(c.contains("uint64_t d2i; /* channel id */"));
    }

    #[test]
    fn exit_rearms_the_head() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> d2i!pkt -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(run_case_of(c, "FIC_LOC_INIT_1").contains("at = FIC_LOC_0; continue;"));
        assert!(run_case_of(c, "FIC_LOC_1").contains("at = FIC_LOC_0; continue;"));
    }

    #[test]
    fn computational_choice_with_default() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "rx: bool;\n\
                 evt probe: rx = extc.poll();\n\
                 import \"ext.c\" as extc;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     o2d?pkt -> Handle();\n\
                     Notified();\n\
                 }\n\
                 proc Handle() {\n\
                     probe -> Skip;\n\
                     [rx] d2i!pkt -> Skip\n\
                  [] [!rx] Div\n\
                  default Skip;\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");

        // The helper is inlined at the location its reference reaches.
        assert!(c.contains("FIC_LOC_2, /* Handle */"));
        assert!(run_case_of(c, "FIC_LOC_2").contains("fic_evt_probe();"));
        // The choice is a guard chain with Lean's default guard, then hang.
        let choice = run_case_of(c, "FIC_LOC_3");
        assert!(choice.contains("if (rx) {"), "{choice}");
        assert!(choice.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(choice.contains("if (!(rx)) {"));
        assert!(choice.contains("if (!(((rx) && (true)) || (((!(rx)) && (true)) || (false)))) {"));
        assert!(choice.contains("at = FIC_LOC_1; continue;"));
        assert!(choice.contains("fic_hang(); /* no edge enabled */"));
        assert!(c.contains("rx = poll();"));
        assert!(c.contains("#include <ext.c>"));
    }

    #[test]
    fn div_hangs() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Div; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(run_case_of(c, "FIC_LOC_2").contains("fic_hang();\n            return;"));
        assert!(c.contains("FIC_LOC_3, /* hang */"));
        assert!(run_case_of(c, "FIC_LOC_3").contains("fic_hang();"));
    }

    #[test]
    fn tail_reference_is_a_back_edge() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "done: bool;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?pkt -> Drain(); Notified(); }\n\
                 proc Drain() {\n\
                     [done] Skip\n\
                  default (d2i!pkt -> Drain());\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let drain = run_case_of(c, "FIC_LOC_2");
        assert!(drain.starts_with("case FIC_LOC_2: /* Drain */"));
        assert!(drain.contains("if (done) {"));
        assert!(drain.contains("if (!(((done) && (true)) || (false))) {"));
        assert!(drain.contains("at = FIC_LOC_2; continue;"), "{drain}");
    }

    #[test]
    fn unguarded_edge_ends_the_chain() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "b: bool;\n\
                 evt a: b = true;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Step(); Notified(); }\n\
                 proc Step() { a -> Skip [] [b] d2i!x -> Skip default Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let step = run_case_of(c, "FIC_LOC_2");
        assert!(
            step.contains("fic_evt_a();\n            at = FIC_LOC_1; continue;"),
            "{step}"
        );
        // Nothing after the unguarded edge: no guard test, no park, no hang.
        assert!(!step.contains("if ("), "{step}");
        assert!(!step.contains("fic_hang"), "{step}");
    }

    #[test]
    fn mixed_location_runs_the_computation_first_then_parks() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "g: bool;\n\
                 evt a: g = true;\n\
                 @bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Loop(); }\n\
                 proc Loop() { [g] o2d?x -> Loop() [] [!g] a -> Loop(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let head = run_case_of(c, "FIC_LOC_0");
        assert!(head.contains("if (!(g)) {"));
        assert!(
            head.contains("fic_evt_a();\n                at = FIC_LOC_0; continue;"),
            "{head}"
        );
        assert!(head.contains("/* mixed location: park after the computation */"));
        assert!(head.contains("fic_loc = FIC_LOC_0; return;"));
        // The receive's guard is evaluated at dispatch time.
        assert!(notified_of(c).contains("if (ch == (microkit_channel)o2d && (g)) {"));
    }

    #[test]
    fn blocking_choice_dispatches_both_channels() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() {\n\
                     o2d?x -> d2i!x -> Skip\n\
                  [] d2i?y -> o2d!y -> Skip;\n\
                     Notified();\n\
                 }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(dispatch.contains("if (ch == (microkit_channel)d2i)"));
        // Both arms live under the one resume point.
        assert_eq!(dispatch.matches("case FIC_LOC_").count(), 1);
        assert!(c.contains("static uint8_t x; /* receive binder on o2d */"));
        assert!(c.contains("static uint8_t y; /* receive binder on d2i */"));
    }

    #[test]
    fn non_tail_blocking_helper_is_inlined() {
        // A first reference to a helper flattens it in place: the receive
        // resumes at the location that continues the caller's sequence.
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { Wait(); d2i!0 -> Skip; }\n\
                 proc Wait() { o2d?x -> Skip; }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(notified_of(c).contains("fic_run(FIC_LOC_2); return;"));
        let after = run_case_of(c, "FIC_LOC_2");
        assert!(after.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(after.contains("at = FIC_LOC_1; continue;"));
    }

    #[test]
    fn receive_in_init_is_rejected() {
        let err = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { o2d?x -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("must not contain channel receives"),
            "got: {err}"
        );
    }

    #[test]
    fn bind_selects_entry() {
        // `@bind(microkit.notified)` — not the process name or declaration
        // order — selects the notification handler. Here the bound handler
        // is declared second and named `Handler`; `Other` is never
        // referenced, so nothing of it is generated.
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 proc Other() { o2d?x -> Other(); }\n\
                 @bind(microkit.notified)\n\
                 proc Handler() { d2i?y -> Handler(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        assert!(c.contains("FIC_LOC_0, /* Handler */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)d2i)"));
        assert!(!dispatch.contains("if (ch == (microkit_channel)o2d)"));
        assert!(c.contains("static uint8_t y; /* receive binder on d2i */"));
        assert!(!c.contains("static uint8_t x;"));
    }

    #[test]
    fn irq_await_and_ack() {
        let files = emit(&project(
            "ProtectionDomain eth(99, 42);\n\
             ProtectionDomain dd(30);\n\
             Chan o2d = eth <-> dd;",
            &[(
                "eth",
                "@bind(microkit.init)\n\
                 proc Init() { Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { irq?42 -> o2d!1 -> irq!42 -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "eth.c");
        assert!(c.contains("uint64_t irq_ch; /* IRQ channel id */"));
        let dispatch = notified_of(c);
        assert!(dispatch.contains("if (ch == (microkit_channel)irq_ch)"));
        assert!(dispatch.contains("fic_trace(FIC_EV_IRQ_AWAIT, irq_ch, 42);"));
        assert!(c.contains("microkit_irq_ack((microkit_channel)irq_ch);"));
    }

    #[test]
    fn init_graph_runs_before_the_handler() {
        let files = emit(&project(
            FORWARDER_FIS,
            &[(
                "dd",
                "@bind(microkit.init)\n\
                 proc Init() { d2i!0 -> Skip; }\n\
                 @bind(microkit.notified)\n\
                 proc Notified() { o2d?x -> Notified(); }",
            )],
        ))
        .unwrap();
        let c = unit(&files, "dd.c");
        let boot = run_case_of(c, "FIC_LOC_INIT_0");
        assert!(boot.contains("microkit_notify((microkit_channel)d2i);"));
        assert!(boot.contains("at = FIC_LOC_INIT_1; continue;"));
    }
}
