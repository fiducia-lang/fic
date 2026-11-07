//! The checks on what a branch starts with: `defaultRecvFree`
//! ([`check_default_recv_free`]) from `WellFormed.lean` and `recvHeaded`
//! ([`check_recv_headed`]) from `Microkit.lean`.

use std::ops::Range;

use crate::ast::IrqKind;
use crate::base::ProcId;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Body, Comm, Event, Proc, Tast, TyEnv};

/// No branch directly under a `default` heads a receive
/// (`WellFormed.lean`'s `defaultRecvFree`): the default fires when no
/// branch guard holds, and a guard cannot see that a buffer is empty.
///
/// # Errors
///
/// One diagnostic per such branch, at its receive.
pub fn check_default_recv_free(tast: &Tast) -> Result<(), Diagnostics> {
    let Tast { tenv, bodies } = tast;
    let mut errors = Vec::new();
    for (pd, body) in bodies.iter_enumerated() {
        let file = tenv.pds[pd].fi.display().to_string();
        for process in body.processes.iter() {
            let inside = Inside {
                tenv,
                name: &process.sig.name,
                span: &process.sig.span,
                file: &file,
            };
            default_recv_free(&process.body, &inside, &mut errors);
        }
    }
    Diagnostics::finish(errors, ())
}

/// The process a `default_recv_free` walk is in, for its diagnostics.
struct Inside<'a> {
    tenv: &'a TyEnv,
    name: &'a str,
    span: &'a Range<usize>,
    file: &'a str,
}

fn default_recv_free(term: &Proc, inside: &Inside<'_>, errors: &mut Vec<Diagnostic>) {
    match term {
        Proc::Skip | Proc::Div | Proc::Decl(_) | Proc::Ref { .. } => {}
        Proc::Prefix(_, rest) | Proc::Guard(_, rest) => {
            default_recv_free(rest, inside, errors);
        }
        Proc::Seq(parts) => {
            for part in parts {
                default_recv_free(part, inside, errors);
            }
        }
        Proc::Choice { branches, default } => {
            if default.is_some() {
                for leaf in branches.iter().flat_map(branch_leaves) {
                    let (chan, span) = match leaf {
                        Proc::Prefix(Event::Comm(Comm::Recv { chan, span, .. }), _) => {
                            (inside.tenv.chans[*chan].name.clone(), span.clone())
                        }
                        Proc::Prefix(
                            Event::Irq {
                                irq,
                                kind: IrqKind::Await,
                            },
                            _,
                        ) => (format!("irq {irq}"), inside.span.clone()),
                        _ => continue,
                    };
                    errors.push(Diagnostic::at(
                        format!(
                            "process `{}`: a branch of a `default` choice may not begin with a receive (`{chan}?…`) — the default's guard cannot see an empty buffer",
                            inside.name
                        ),
                        span,
                        inside.file,
                    ));
                }
            }
            for branch in branches.iter().chain(default.as_deref()) {
                default_recv_free(branch, inside, errors);
            }
        }
    }
}

/// The leaves of a branch under the ⊤-guard convention (`branchesOf`):
/// through guards and nested plain choices.
fn branch_leaves(branch: &Proc) -> Vec<&Proc> {
    match branch {
        Proc::Guard(_, inner) => branch_leaves(inner),
        Proc::Choice {
            branches,
            default: None,
        } => branches.iter().flat_map(branch_leaves).collect(),
        leaf => vec![leaf],
    }
}

/// The process bound to `microkit.notified` is receive-headed
/// (`Microkit.lean`'s `recvHeaded`): its head — through `[]`, the left of
/// `;` and a helper's body — is a receive (`c?x`) or an IRQ await
/// (`irq?N`); no guard and no `default` at the top. The kernel invokes the
/// handler for a message, which the head consumes; a handler whose head can
/// run without one never returns to the kernel.
///
/// # Errors
///
/// One diagnostic per such entry point, at its declaration.
pub fn check_recv_headed(tast: &Tast) -> Result<(), Diagnostics> {
    let Tast { tenv, bodies } = tast;
    let mut errors = Vec::new();
    for (pd, body) in bodies.iter_enumerated() {
        let bound = |entry: &str| {
            body.entries
                .iter()
                .find(|e| e.platform == "microkit" && e.entry == entry)
                .map(|e| e.process)
        };
        // An unbound entry point is the backend's diagnostic, not this one's.
        let (Some(_), Some(notified)) = (bound("init"), bound("notified")) else {
            continue;
        };
        let decl = &body.processes[notified].sig;
        let mut visiting = vec![notified];
        if !recv_headed(&body.processes[notified].body, body, &mut visiting) {
            errors.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with a receive (`c?x`) or an IRQ await (`irq?N`) — the kernel invokes it for a message",
                    decl.name
                ),
                decl.span.clone(),
                &tenv.pds[pd].fi,
            ));
        }
    }
    Diagnostics::finish(errors, ())
}

/// `visiting`: the processes whose bodies are being unfolded, so a
/// reference back to one of them is not unfolded again.
fn recv_headed(term: &Proc, body: &Body, visiting: &mut Vec<ProcId>) -> bool {
    match term {
        Proc::Prefix(
            Event::Comm(Comm::Recv { .. })
            | Event::Irq {
                kind: IrqKind::Await,
                ..
            },
            _,
        ) => true,
        Proc::Choice {
            branches,
            default: None,
        } => branches.iter().all(|b| recv_headed(b, body, visiting)),
        // Declarations are not steps: the head is the first step after them.
        Proc::Seq(parts) => parts
            .iter()
            .find(|p| !matches!(p, Proc::Decl(_)))
            .is_some_and(|first| recv_headed(first, body, visiting)),
        Proc::Ref { process, .. } => {
            if visiting.contains(process) {
                return false;
            }
            visiting.push(*process);
            let headed = recv_headed(&body.processes[*process].body, body, visiting);
            visiting.pop();
            headed
        }
        Proc::Skip
        | Proc::Div
        | Proc::Decl(_)
        | Proc::Prefix(..)
        | Proc::Guard(..)
        | Proc::Choice { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tast::env::built;

    const DECLS: &str =
        "g: bool; h: bool; b: bool;\nevt a: {}\nevt b: {}\nevt poll: {}\nevt fwd: {}\n";

    /// The default-head check over one program `p`.
    fn rast(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let (tast, _) = built(fis, &[("p", &format!("{fi}\n{DECLS}"))]).expect("builds");
        check_default_recv_free(&tast)
    }

    const PD: &str =
        "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan c = q --> p;\nChan d = q --> p;";

    #[test]
    fn receive_under_default_is_rejected() {
        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { [b] c? -> Skip default a -> Skip; }",
        )
        .unwrap_err();
        assert!(
            err.0[0]
                .message()
                .contains("may not begin with a receive (`c?…`)"),
            "{}",
            err.0[0].message()
        );
        // A plain choice may head with receives.
        assert!(rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c? -> Skip [] d? -> Skip; }",
        )
        .is_ok());
    }

    /// The receive-headed check over one program `p`.
    fn heads(fi: &str) -> Result<(), Diagnostics> {
        // `q` only sends, so no handler of its own could be receive-headed:
        // it binds nothing, and the check has only `p` to look at.
        let (tast, _) = built(PD, &[("p", &format!("{fi}\n{DECLS}")), ("q", "")]).expect("builds");
        check_recv_headed(&tast)
    }

    #[test]
    fn notified_must_be_receive_headed() {
        const INIT: &str = "@bind(microkit.init) proc Init() { Skip; }\n";
        for body in [
            "Skip;",
            "a -> c? -> Notified();",
            "[g] c? -> Notified();",
            "c? -> Notified() default Skip;",
            "Step(); c? -> Notified();",
        ] {
            let err = heads(&format!(
                "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\nproc Step() {{ a -> Skip; }}"
            ))
            .unwrap_err();
            assert!(
                err.0[0]
                    .message()
                    .contains("`Notified` bound to `microkit.notified` is not receive-headed"),
                "{body}: {}",
                err.0[0].message()
            );
            assert_eq!(err.0[0].filename(), Some("p.fi"));
        }
        for body in [
            "c? -> Notified();",
            "y: int; c? -> Notified();",
            "c? -> a -> Skip [] d? -> Skip; Notified();",
            "Loop();",
            "irq?7 -> Notified();",
        ] {
            assert!(
                heads(&format!(
                    "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\nproc Loop() {{ c? -> Loop(); }}"
                ))
                .is_ok(),
                "{body}"
            );
        }
    }
}
