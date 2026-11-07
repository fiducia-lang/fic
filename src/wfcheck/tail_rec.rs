//! `tailRec` (`WellFormed.lean`): every reference to a process being lowered
//! is in tail position, as [`check_tail_rec`].

use std::path::Path;

use crate::base::ProcId;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Body, Proc, Tast};

/// Every reference to a process being lowered is in tail position
/// (`WellFormed.lean`'s `tailRec`), so it is a back-edge to that process's
/// head and the graph is finite. Walked from each bound entry point: a
/// first reference to a helper opens it (Lean's `μ`), and inside a non-last
/// operand of `;` every open process is out of reach — its continuation
/// would need a return stack.
///
/// # Errors
///
/// One diagnostic per such reference, at the reference.
pub fn check_tail_rec(tast: &Tast) -> Result<(), Diagnostics> {
    let Tast { tenv, bodies } = tast;
    let mut errors = Vec::new();
    for (pd, body) in bodies.iter_enumerated() {
        for (id, entry) in body.processes.iter_enumerated() {
            if body.entries.iter().any(|e| e.process == id) {
                let mut open = vec![(id, false)];
                let file = &tenv.pds[pd].fi;
                tail_rec(&entry.body, &mut open, body, file, &mut errors);
            }
        }
    }
    Diagnostics::finish(errors, ())
}

/// `open`: the processes whose bodies enclose `term`, each with whether a
/// reference to it here would be non-tail.
fn tail_rec(
    term: &Proc,
    open: &mut Vec<(ProcId, bool)>,
    body: &Body,
    file: &Path,
    errors: &mut Vec<Diagnostic>,
) {
    match term {
        Proc::Skip | Proc::Div | Proc::Decl(_) => {}
        Proc::Ref { process, span, .. } => {
            if let Some((_, non_tail)) = open.iter().find(|(p, _)| p == process) {
                if *non_tail {
                    let name = &body.processes[*process].sig.name;
                    let inside = open
                        .last()
                        .map_or("", |(p, _)| body.processes[*p].sig.name.as_str());
                    errors.push(Diagnostic::at(
                        format!(
                            "process `{name}` is referenced in non-tail position inside `{inside}` — its continuation would need a return stack"
                        ),
                        span.clone(),
                        file,
                    ));
                }
            } else {
                open.push((*process, false));
                tail_rec(&body.processes[*process].body, open, body, file, errors);
                open.pop();
            }
        }
        Proc::Prefix(_, rest) | Proc::Guard(_, rest) => {
            tail_rec(rest, open, body, file, errors);
        }
        Proc::Seq(parts) => {
            let last = parts.len().saturating_sub(1);
            for (i, part) in parts.iter().enumerate() {
                if i == last {
                    tail_rec(part, open, body, file, errors);
                } else {
                    let mut closed: Vec<_> = open.iter().map(|(p, _)| (*p, true)).collect();
                    tail_rec(part, &mut closed, body, file, errors);
                }
            }
        }
        Proc::Choice { branches, default } => {
            for branch in branches.iter().chain(default.as_deref()) {
                tail_rec(branch, open, body, file, errors);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tast::env::built;

    const DECLS: &str =
        "g: bool; h: bool; b: bool;\nevt a: {}\nevt b: {}\nevt poll: {}\nevt fwd: {}\n";

    /// The check over one program `p`.
    fn rast(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let (tast, _) = built(fis, &[("p", &format!("{fi}\n{DECLS}"))]).expect("builds");
        check_tail_rec(&tast)
    }

    const PD: &str =
        "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan c = q --> p;\nChan d = q --> p;";

    #[test]
    fn non_tail_reference_to_an_open_process_is_rejected() {
        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { Loop(); }\n\
             proc Loop() { a -> Loop(); b -> Skip; }",
        )
        .unwrap_err();
        assert!(
            err.0[0]
                .message()
                .contains("`Loop` is referenced in non-tail position inside `Loop`"),
            "{}",
            err.0[0].message()
        );
        assert_eq!(err.0[0].filename(), Some("p.fi"));

        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c? -> Notified(); a -> Skip; }",
        )
        .unwrap_err();
        assert!(err.0[0]
            .message()
            .contains("`Notified` is referenced in non-tail position"));

        // A helper inlined in non-tail position may not reach back to the entry.
        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { Step(); b -> Skip; }\n\
             proc Step() { a -> Notified(); }",
        )
        .unwrap_err();
        assert!(err.0[0]
            .message()
            .contains("`Notified` is referenced in non-tail position"));
    }

    #[test]
    fn first_references_and_tail_references_are_fine() {
        // `Drain()` non-tail inside `HandleRx` is a first reference (a closed
        // loop of its own); `Drain()` inside `Drain` is a tail back-edge.
        assert!(rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c? -> HandleRx(); Notified(); }\n\
             proc HandleRx() { a -> Skip; Drain(); b -> Skip; }\n\
             proc Drain() { poll -> Skip; [g] fwd -> Drain() [] [h] Drain() default Skip; }",
        )
        .is_ok());
    }
}
