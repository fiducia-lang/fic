//! Call sites of imported functions in a `.fi` program, with how each
//! call's value is used — the information both the C backend (prototypes)
//! and the contract checks need.

use crate::ast::{CExpr, CommKind, Event, Expr, ExprKind, Process, Program, Statement};
use crate::rast;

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

/// One call site in the resolved AST.
#[derive(Debug, Clone)]
pub struct Site<'a> {
    /// What is called.
    pub callee: &'a rast::Callee,
    /// How the result is used.
    pub usage: Usage,
}

/// Every call site of a resolved program, in the order of
/// [`collect_calls`].
pub fn call_sites(program: &rast::Program) -> Vec<Site<'_>> {
    let mut out = Vec::new();
    for ev in program.events.iter() {
        for stmt in &ev.body {
            match stmt {
                rast::Stmt::Call(e) => sites_in_expr(e, Usage::Statement, &mut out),
                rast::Stmt::Assign { rhs, .. } => sites_in_expr(rhs, Usage::Value, &mut out),
                rast::Stmt::Decl(_) => {}
            }
        }
    }
    for decl in program.processes.iter() {
        sites_in_proc(&decl.body, &mut out);
    }
    out
}

fn sites_in_expr<'a>(e: &'a rast::Expr, usage: Usage, out: &mut Vec<Site<'a>>) {
    match &e.kind {
        rast::ExprKind::Call { callee, args } => {
            out.push(Site { callee, usage });
            let inner = if usage == Usage::Guard {
                Usage::Guard
            } else {
                Usage::Value
            };
            for arg in args {
                sites_in_expr(arg, inner, out);
            }
        }
        rast::ExprKind::Unary { operand, .. } => sites_in_expr(operand, usage, out),
        rast::ExprKind::Field { base, .. } => sites_in_expr(base, usage, out),
        rast::ExprKind::Binary { lhs, rhs, .. } => {
            sites_in_expr(lhs, usage, out);
            sites_in_expr(rhs, usage, out);
        }
        rast::ExprKind::Lit(_)
        | rast::ExprKind::Var(_)
        | rast::ExprKind::Vaddr(_)
        | rast::ExprKind::Sizeof(_) => {}
    }
}

fn sites_in_proc<'a>(p: &'a rast::Proc, out: &mut Vec<Site<'a>>) {
    match p {
        rast::Proc::Prefix(comm, rest) => {
            if let rast::Comm::Send { expr, .. } = comm {
                sites_in_expr(expr, Usage::Value, out);
            }
            sites_in_proc(rest, out);
        }
        rast::Proc::Guard(expr, inner) => {
            sites_in_expr(expr, Usage::Guard, out);
            sites_in_proc(inner, out);
        }
        rast::Proc::Seq(parts) => {
            for part in parts {
                sites_in_proc(part, out);
            }
        }
        rast::Proc::Choice { branches, default } => {
            for b in branches.iter().chain(default.as_deref()) {
                sites_in_proc(b, out);
            }
        }
        rast::Proc::Skip | rast::Proc::Div | rast::Proc::Ref { .. } | rast::Proc::Decl(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_program;
    use crate::rast::tree::built;
    use crate::rast::{Idx, ProgId};

    const PROGRAM: &str = r#"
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
"#;

    const EXPECTED: [(&str, Usage); 7] = [
        ("io.say_ping", Usage::Statement),
        ("io.tally", Usage::Value),
        ("io.log", Usage::Statement),
        ("io.peek", Usage::Value),
        ("io.first", Usage::Value),
        ("io.keep_playing", Usage::Guard),
        ("io.done", Usage::Guard),
    ];

    #[test]
    fn finds_calls_with_their_usage() {
        let program = parse_program(PROGRAM).unwrap();
        let summary: Vec<(String, Usage)> = collect_calls(&program)
            .iter()
            .map(|s| (format!("{}.{}", s.call.alias, s.call.fn_name), s.usage))
            .collect();
        let expected: Vec<(String, Usage)> = EXPECTED
            .iter()
            .map(|(n, u)| ((*n).to_owned(), *u))
            .collect();
        assert_eq!(summary, expected);
    }

    #[test]
    fn resolved_sites_come_in_the_same_order() {
        let fis = "ProtectionDomain ping(100); ProtectionDomain pong(101);\n\
                   Chan ball = ping <-> pong;";
        let (rast, _) = built(fis, &[("ping", PROGRAM)]).expect("builds");
        let program = &rast.programs[ProgId::new(0)];
        let summary: Vec<(String, Usage)> = call_sites(program)
            .iter()
            .map(|s| match s.callee {
                rast::Callee::Unread { import, name } => (
                    format!("{}.{name}", program.imports[*import].alias),
                    s.usage,
                ),
                rast::Callee::Foreign { .. } => panic!("no module is read here"),
            })
            .collect();
        let expected: Vec<(String, Usage)> = EXPECTED
            .iter()
            .map(|(n, u)| ((*n).to_owned(), *u))
            .collect();
        assert_eq!(summary, expected);
    }
}
