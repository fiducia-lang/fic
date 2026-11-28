//! Call sites of imported functions in a `.fi` program, with how each
//! call's value is used — the information both the C backend (prototypes)
//! and the contract checks need.

use crate::base::FfnId;
use crate::tast::{Body, Call, Comm, Event, Expr, ExprKind, Proc, Stmt};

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
#[derive(Debug, Clone, Copy)]
pub struct Site {
    /// What is called.
    pub callee: FfnId,
    /// How the result is used.
    pub usage: Usage,
}

/// Every call site in a program: event bodies (statements, assignments,
/// nested arguments), then send payloads and process guards.
pub fn call_sites(body: &Body) -> Vec<Site> {
    let mut out = Vec::new();
    for evt in body.events.iter() {
        for stmt in &evt.body {
            match stmt {
                Stmt::Call(call) => sites_in_call(call, Usage::Statement, &mut out),
                Stmt::Assign { rhs, .. } => sites_in_expr(rhs, Usage::Value, &mut out),
                Stmt::Decl(_) | Stmt::Dbg { .. } => {}
            }
        }
    }
    for decl in body.processes.iter() {
        sites_in_proc(&decl.body, &mut out);
    }
    out
}

/// The call, then the calls in its arguments, whose values it uses.
fn sites_in_call(call: &Call, usage: Usage, out: &mut Vec<Site>) {
    out.push(Site {
        callee: call.callee,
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

fn sites_in_expr(e: &Expr, usage: Usage, out: &mut Vec<Site>) {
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
        | ExprKind::Ready(_)
        | ExprKind::Sizeof { .. } => {}
    }
}

fn sites_in_proc(p: &Proc, out: &mut Vec<Site>) {
    match p {
        Proc::Prefix(event, rest) => {
            if let Event::Comm(Comm::Send {
                expr: Some(expr), ..
            }) = event
            {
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
        Proc::Choice(branches) => {
            for b in branches {
                sites_in_proc(b, out);
            }
        }
        Proc::Skip | Proc::Div | Proc::Ref { .. } | Proc::Decl(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{Idx, PdId};
    use crate::tast::env::built_with;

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
    back?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) != 0 && io.done() == 0] ball!0 -> Notified()
 default Skip;
}
"#;

    /// Each call's function, by name, and how its value is used. The guard's
    /// calls come twice: the desugared `default` negates that guard, as the
    /// Ccfg always evaluated it.
    const EXPECTED: [(&str, Usage); 9] = [
        ("say_ping", Usage::Statement),
        ("tally", Usage::Value),
        ("log", Usage::Statement),
        ("peek", Usage::Value),
        ("first", Usage::Value),
        ("keep_playing", Usage::Guard),
        ("done", Usage::Guard),
        ("keep_playing", Usage::Guard),
        ("done", Usage::Guard),
    ];

    #[test]
    fn finds_calls_with_their_usage() {
        let fis = "MemoryRegion court(0x1000);\nMemoryRegion back_court(0x1000);\n\
                   ProtectionDomain ping(100); ProtectionDomain pong(101);\n\
                   Chan ball = ping --> pong via court<uint8>;\n\
                   Chan back = pong --> ping via back_court<uint8>;";
        let (tast, _) = built_with(fis, &[("ping", PROGRAM)], "pingpong.pnk", PNK).expect("builds");
        let body = &tast.bodies[PdId::new(0)];
        let summary: Vec<(&str, Usage)> = call_sites(body)
            .iter()
            .map(|s| (tast.tenv.ffis[s.callee].name.as_str(), s.usage))
            .collect();
        assert_eq!(summary, EXPECTED);
    }
}
