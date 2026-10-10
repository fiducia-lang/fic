//! Call sites of imported functions in a `.fi` program, with how each
//! call's value is used — the information both the C backend (prototypes)
//! and the contract checks need.

use crate::ast::{CExpr, CommKind, Event, Expr, ExprKind, Process, Program, Statement};

/// How a call's return value is consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Usage {
    /// Statement position in an event body: the value is discarded.
    Statement,
    /// Part of an expression whose value is used (assignment right-hand side,
    /// send payload, argument of another call).
    Value,
    /// Inside a process guard: used as (part of) a boolean condition.
    Guard,
}

/// One call site.
#[derive(Debug, Clone)]
pub struct CallSite<'a> {
    /// The call expression.
    pub call: &'a CExpr,
    /// How the result is used.
    pub usage: Usage,
}

/// Every call site in a program: event bodies (statements, assignments,
/// nested arguments), send payloads and process guards.
pub fn collect_calls(program: &Program) -> Vec<CallSite<'_>> {
    let mut out = Vec::new();
    for ev in &program.events {
        for stmt in &ev.body {
            match stmt {
                Statement::Call(c) => {
                    out.push(CallSite {
                        call: c,
                        usage: Usage::Statement,
                    });
                    for arg in &c.args {
                        calls_in_expr(arg, Usage::Value, &mut out);
                    }
                }
                Statement::Assign(a) => calls_in_expr(&a.rhs, Usage::Value, &mut out),
                Statement::Decl(_) => {}
            }
        }
    }
    for decl in &program.processes {
        calls_in_process(&decl.body, &mut out);
    }
    out
}

fn calls_in_expr<'a>(e: &'a Expr, usage: Usage, out: &mut Vec<CallSite<'a>>) {
    match &e.kind {
        ExprKind::Vaddr(never) => match *never {},
        ExprKind::Call(c) => {
            out.push(CallSite { call: c, usage });
            for arg in &c.args {
                // Arguments are values whatever the enclosing context, but a
                // guard's arguments still run inside the guard.
                let inner = if usage == Usage::Guard {
                    Usage::Guard
                } else {
                    Usage::Value
                };
                calls_in_expr(arg, inner, out);
            }
        }
        ExprKind::Unary { operand, .. } => calls_in_expr(operand, usage, out),
        ExprKind::Field { expr, .. } => calls_in_expr(expr, usage, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            calls_in_expr(lhs, usage, out);
            calls_in_expr(rhs, usage, out);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) | ExprKind::Sizeof(_) => {}
    }
}

fn calls_in_process<'a>(p: &'a Process, out: &mut Vec<CallSite<'a>>) {
    match p {
        Process::Prefix(event, rest) => {
            if let Event::CMEvent {
                kind: CommKind::Send { expr },
                ..
            } = event
            {
                calls_in_expr(expr, Usage::Value, out);
            }
            calls_in_process(rest, out);
        }
        Process::Guard(expr, inner) => {
            calls_in_expr(expr, Usage::Guard, out);
            calls_in_process(inner, out);
        }
        Process::Seq(parts) => {
            for part in parts {
                calls_in_process(part, out);
            }
        }
        Process::Choice { branches, default } => {
            for b in branches {
                calls_in_process(b, out);
            }
            if let Some(d) = default {
                calls_in_process(d, out);
            }
        }
        Process::Skip | Process::Div | Process::ProcessRef { .. } | Process::Decl(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_program;

    #[test]
    fn finds_calls_with_their_usage() {
        let program = parse_program(
            r#"
import "pingpong.pnk" as io;
rounds: int;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
evt nested:   io.log(io.peek(1) + 1);
@bind(microkit.init)
proc Init() { ball!io.first() -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) && !io.done()] ball!0 -> Notified()
 default Skip;
}
"#,
        )
        .unwrap();
        let sites = collect_calls(&program);
        let summary: Vec<(String, Usage)> = sites
            .iter()
            .map(|s| {
                (
                    format!("{}.{}", s.call.callee.alias, s.call.callee.fn_name),
                    s.usage,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("io.say_ping".to_string(), Usage::Statement),
                ("io.tally".to_string(), Usage::Value),
                ("io.log".to_string(), Usage::Statement),
                ("io.peek".to_string(), Usage::Value),
                ("io.first".to_string(), Usage::Value),
                ("io.keep_playing".to_string(), Usage::Guard),
                ("io.done".to_string(), Usage::Guard),
            ]
        );
    }
}
