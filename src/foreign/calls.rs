//! Call sites of imported functions in a `.fi` program, with how each
//! call's value is used — the information both the C backend (prototypes)
//! and the contract checks need.

use crate::rast::Callee;
use crate::tast::{Call, Comm, Event, Expr, ExprKind, Proc, ProgramBodies, Stmt};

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
pub struct Site<'a> {
    /// What is called.
    pub callee: &'a Callee,
    /// How the result is used.
    pub usage: Usage,
}

/// Every call site in a program: event bodies (statements, assignments,
/// nested arguments), then send payloads and process guards.
pub fn call_sites(program: &ProgramBodies) -> Vec<Site<'_>> {
    let mut out = Vec::new();
    for evt in program.events.iter() {
        for stmt in &evt.body {
            match stmt {
                Stmt::Call(call) => sites_in_call(call, Usage::Statement, &mut out),
                Stmt::Assign { rhs, .. } => sites_in_expr(rhs, Usage::Value, &mut out),
                Stmt::Decl(_) => {}
            }
        }
    }
    for decl in program.processes.iter() {
        sites_in_proc(&decl.body, &mut out);
    }
    out
}

/// The call, then the calls in its arguments, whose values it uses.
fn sites_in_call<'a>(call: &'a Call, usage: Usage, out: &mut Vec<Site<'a>>) {
    out.push(Site {
        callee: &call.callee,
        usage,
    });
    let inner = if usage == Usage::Guard {
        Usage::Guard
    } else {
        Usage::Value
    };
    for arg in &call.args {
        sites_in_expr(arg, inner, out);
    }
}

fn sites_in_expr<'a>(e: &'a Expr, usage: Usage, out: &mut Vec<Site<'a>>) {
    match &e.kind {
        ExprKind::Call(call) => sites_in_call(call, usage, out),
        ExprKind::Unary { operand, .. } | ExprKind::Cast { expr: operand, .. } => {
            sites_in_expr(operand, usage, out);
        }
        ExprKind::Field { base, .. } => sites_in_expr(base, usage, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            sites_in_expr(lhs, usage, out);
            sites_in_expr(rhs, usage, out);
        }
        ExprKind::Lit(_)
        | ExprKind::Var(_)
        | ExprKind::Vaddr(_)
        | ExprKind::Paddr(_)
        | ExprKind::Sizeof { .. } => {}
    }
}

fn sites_in_proc<'a>(p: &'a Proc, out: &mut Vec<Site<'a>>) {
    match p {
        Proc::Prefix(event, rest) => {
            if let Event::Comm(Comm::Send { expr, .. }) = event {
                sites_in_expr(expr, Usage::Value, out);
            }
            sites_in_proc(rest, out);
        }
        Proc::Guard(expr, inner) => {
            sites_in_expr(expr, Usage::Guard, out);
            sites_in_proc(inner, out);
        }
        Proc::Seq(parts) => {
            for part in parts {
                sites_in_proc(part, out);
            }
        }
        Proc::Choice { branches, default } => {
            for b in branches.iter().chain(default.as_deref()) {
                sites_in_proc(b, out);
            }
        }
        Proc::Skip | Proc::Div | Proc::Ref { .. } | Proc::Decl(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::{Idx, ProgId};
    use crate::tast::tree::built_with;

    /// `pingpong.pnk`: the exports in the order `EXPECTED` indexes them.
    const PNK: &str = "\
export fun 1 say_ping() { return 0; }
export fun 1 tally(1 r) { return r + 1; }
export fun 1 log(1 v) { return 0; }
export fun 1 peek(1 n) { return n; }
export fun 1 first() { return 0; }
export fun 1 keep_playing(1 r) { return r < 5; }
export fun 1 done() { return 0; }
";

    const PROGRAM: &str = r#"
import "pingpong.pnk" as io;
rounds: uint;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
evt nested:   io.log(io.peek(1) + 1);
@bind(microkit.init)
proc Init() { ball!(io.first() as uint8) -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) != 0 && io.done() == 0] ball!0 -> Notified()
 default Skip;
}
"#;

    /// Each call's function, as its index among `PNK`'s exports, and how
    /// its value is used.
    const EXPECTED: [(u32, Usage); 7] = [
        (0, Usage::Statement), // io.say_ping
        (1, Usage::Value),     // io.tally
        (2, Usage::Statement), // io.log
        (3, Usage::Value),     // io.peek
        (4, Usage::Value),     // io.first
        (5, Usage::Guard),     // io.keep_playing
        (6, Usage::Guard),     // io.done
    ];

    #[test]
    fn finds_calls_with_their_usage() {
        let fis = "ProtectionDomain ping(100); ProtectionDomain pong(101);\n\
                   Chan ball = ping <-> pong;";
        let (tcx, tast, _) =
            built_with(fis, &[("ping", PROGRAM)], "pingpong.pnk", PNK).expect("builds");
        let program = &tast.programs[ProgId::new(0)];
        let summary: Vec<(u32, Usage)> = call_sites(program)
            .iter()
            .map(|s| {
                let decls = &tcx.decls.programs[ProgId::new(0)];
                assert_eq!(decls.imports[s.callee.import].alias, "io");
                (s.callee.function.index, s.usage)
            })
            .collect();
        assert_eq!(summary, EXPECTED);
    }
}
