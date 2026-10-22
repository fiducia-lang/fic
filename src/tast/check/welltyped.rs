//! Well-typedness checks over `tast`: **WF2** (`CoreFi` paper, Definition 6.1),
//! and the process-body conditions the Ccfg lowering and its backends rely on —
//! `tailRec` ([`check_tail_rec`]) and `defaultRecvFree`
//! ([`check_default_recv_free`]) from `WellFormed.lean`, `recvHeaded`
//! ([`check_recv_headed`]) from `Microkit.lean`. WF1 and the rest of WF3
//! are not checked here.
//!
//! ## WF2 — acyclic channel dependency graph
//!
//! An edge `r → s` means PD `r` receives from PD `s`, so waits for it; a cycle
//! is a circular wait, a deadlock by construction. A unidirectional channel
//! gives one edge, receiver → sender; `AsyncBi` gives both, so every
//! bidirectional channel fails WF2. Parallel channels between one ordered pair
//! are one edge: dependency is a relation (`WellTyped.lean`'s `dependsOn`).
//!
//! Each cycle is found once, by a DFS from its least PD that enters only
//! greater PDs: O(n · (n + E)), ample at embedded scale; Johnson's algorithm
//! if graphs grow.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use crate::ast::{ChannelKind, IrqKind};
use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{ChanId, Idx, ProcId};
use crate::tast::{Bodies, Comm, Event, Proc, Program, ProgramBodies, TyEnv};

/// A dependency cycle: its PDs from the least, and the channel of each edge.
type Cycle = (Vec<usize>, Vec<ChanId>);

/// Check WF2: the channel dependency graph is acyclic.
///
/// # Errors
///
/// One diagnostic per cycle, naming its PDs and channels, at its first channel.
///
/// # Examples
///
/// ```
/// use fic::ast::Fiducia;
/// use fic::foreign::ForeignModules;
/// use fic::parser::parse_system;
/// use fic::tast::check::welltyped::check_wf2;
///
/// // The check reads the typed tree; the system's declarations type it,
/// // whatever the programs do.
/// let wf2 = |src: &str| {
///     let system = parse_system(src).unwrap();
///     // One program per protection domain, by position; empty `.fi`s here.
///     let programs = system.protection_domains.iter()
///         .map(|_| fic::parser::parse_program("").unwrap())
///         .collect();
///     let fiducia = Fiducia { system, programs };
///     let (env, rast, _) = fic::rast::build(&fiducia, ForeignModules::new()).unwrap();
///     let (tenv, _, _) = fic::tast::build(env, rast).unwrap();
///     check_wf2(&tenv)
/// };
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A --> B;").is_ok());
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A <-> B;").is_err());
/// ```
pub fn check_wf2(tenv: &TyEnv) -> Result<(), Diagnostics> {
    // `adj[r][s]`: the first channel on which `r` receives from `s`.
    let mut adj: Vec<BTreeMap<usize, ChanId>> = vec![BTreeMap::new(); tenv.pds.len()];
    for (id, ch) in tenv.chans.iter_enumerated() {
        let (s, r) = (ch.sender.pd.index(), ch.receiver.pd.index());
        adj[r].entry(s).or_insert(id);
        if ch.kind == ChannelKind::AsyncBi {
            adj[s].entry(r).or_insert(id);
        }
    }

    let mut cycles = Vec::new();
    for start in 0..adj.len() {
        cycles_from(&adj, &mut vec![start], &mut Vec::new(), &mut cycles);
    }

    let pd = |i: usize| tenv.pds[Idx::new(i)].name.as_str();
    let errors = cycles
        .iter()
        .map(|(pds, chans)| {
            let path: Vec<&str> = pds.iter().map(|&i| pd(i)).collect();
            let names: Vec<&str> = chans.iter().map(|&c| tenv.chans[c].name.as_str()).collect();
            // TODO: highlight every channel once `Diagnostic` has secondary spans.
            Diagnostic::at(
                format!(
                    "WF2 violation: channel dependency graph contains a cycle: {} → {} (via channel{}: {})",
                    path.join(" → "),
                    pd(pds[0]),
                    if chans.len() == 1 { "" } else { "s" },
                    names.join(", "),
                ),
                tenv.chans[chans[0]].span.clone(),
                tenv.file.clone(),
            )
        })
        .collect();
    Diagnostics::finish(errors, ())
}

/// Extend `path` from its last PD, recording every edge back to `path[0]`
/// and entering only PDs greater than it.
fn cycles_from(
    adj: &[BTreeMap<usize, ChanId>],
    path: &mut Vec<usize>,
    chans: &mut Vec<ChanId>,
    cycles: &mut Vec<Cycle>,
) {
    let (start, current) = (path[0], path[path.len() - 1]);
    for (&next, &chan) in &adj[current] {
        if next == start {
            let mut closed = chans.clone();
            closed.push(chan);
            cycles.push((path.clone(), closed));
        } else if next > start && !path.contains(&next) {
            path.push(next);
            chans.push(chan);
            cycles_from(adj, path, chans, cycles);
            path.pop();
            chans.pop();
        }
    }
}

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
pub fn check_tail_rec(tenv: &TyEnv, bodies: &Bodies) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, program) in bodies.programs.iter_enumerated() {
        let decls = &tenv.programs[pd];
        for (id, entry) in program.processes.iter_enumerated() {
            if decls.entries.iter().any(|e| e.process == id) {
                let mut open = vec![(id, false)];
                let file = &tenv.pds[pd].fi;
                tail_rec(&entry.body, &mut open, program, decls, file, &mut errors);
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
    program: &ProgramBodies,
    decls: &Program,
    file: &Path,
    errors: &mut Vec<Diagnostic>,
) {
    match term {
        Proc::Skip | Proc::Div | Proc::Decl(_) => {}
        Proc::Ref { process, span, .. } => {
            if let Some((_, non_tail)) = open.iter().find(|(p, _)| p == process) {
                if *non_tail {
                    let name = &decls.processes[*process].name;
                    let inside = open
                        .last()
                        .map_or("", |(p, _)| decls.processes[*p].name.as_str());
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
                tail_rec(
                    &program.processes[*process].body,
                    open,
                    program,
                    decls,
                    file,
                    errors,
                );
                open.pop();
            }
        }
        Proc::Prefix(_, rest) | Proc::Guard(_, rest) => {
            tail_rec(rest, open, program, decls, file, errors);
        }
        Proc::Seq(parts) => {
            let last = parts.len().saturating_sub(1);
            for (i, part) in parts.iter().enumerate() {
                if i == last {
                    tail_rec(part, open, program, decls, file, errors);
                } else {
                    let mut closed: Vec<_> = open.iter().map(|(p, _)| (*p, true)).collect();
                    tail_rec(part, &mut closed, program, decls, file, errors);
                }
            }
        }
        Proc::Choice { branches, default } => {
            for branch in branches.iter().chain(default.as_deref()) {
                tail_rec(branch, open, program, decls, file, errors);
            }
        }
    }
}

/// No branch directly under a `default` heads a receive
/// (`WellFormed.lean`'s `defaultRecvFree`): the default fires when no
/// branch guard holds, and a guard cannot see that a buffer is empty.
///
/// # Errors
///
/// One diagnostic per such branch, at its receive.
pub fn check_default_recv_free(tenv: &TyEnv, bodies: &Bodies) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, program) in bodies.programs.iter_enumerated() {
        let decls = &tenv.programs[pd];
        let file = tenv.pds[pd].fi.display().to_string();
        for (body, decl) in program.processes.iter().zip(decls.processes.iter()) {
            let inside = Inside {
                tenv,
                name: &decl.name,
                span: &decl.span,
                file: &file,
            };
            default_recv_free(&body.body, &inside, &mut errors);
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
pub fn check_recv_headed(tenv: &TyEnv, bodies: &Bodies) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, program) in bodies.programs.iter_enumerated() {
        let decls = &tenv.programs[pd];
        let bound = |entry: &str| {
            decls
                .entries
                .iter()
                .find(|e| e.platform == "microkit" && e.entry == entry)
                .map(|e| e.process)
        };
        // An unbound entry point is the backend's diagnostic, not this one's.
        let (Some(_), Some(notified)) = (bound("init"), bound("notified")) else {
            continue;
        };
        let decl = &decls.processes[notified];
        let mut visiting = vec![notified];
        if !recv_headed(&program.processes[notified].body, program, &mut visiting) {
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
fn recv_headed(term: &Proc, program: &ProgramBodies, visiting: &mut Vec<ProcId>) -> bool {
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
        } => branches.iter().all(|b| recv_headed(b, program, visiting)),
        // Declarations are not steps: the head is the first step after them.
        Proc::Seq(parts) => parts
            .iter()
            .find(|p| !matches!(p, Proc::Decl(_)))
            .is_some_and(|first| recv_headed(first, program, visiting)),
        Proc::Ref { process, .. } => {
            if visiting.contains(process) {
                return false;
            }
            visiting.push(*process);
            let headed = recv_headed(&program.processes[*process].body, program, visiting);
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
    use crate::tast::tree::built;

    fn wf2(src: &str) -> Result<(), Diagnostics> {
        let (tenv, _, _) = built(src, &[]).expect("builds");
        check_wf2(&tenv)
    }

    /// The events and guard variables the body fixtures use.
    const DECLS: &str =
        "g: bool; h: bool; b: bool;\nevt a: {}\nevt b: {}\nevt poll: {}\nevt fwd: {}\n";

    /// Both process-body checks over one program `p`.
    fn rast(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let (tenv, bodies, _) = built(fis, &[("p", &format!("{fi}\n{DECLS}"))]).expect("builds");
        check_tail_rec(&tenv, &bodies)?;
        check_default_recv_free(&tenv, &bodies)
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
             @bind(microkit.notified) proc Notified() { c?x -> Notified(); a -> Skip; }",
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
             @bind(microkit.notified) proc Notified() { c?x -> HandleRx(); Notified(); }\n\
             proc HandleRx() { a -> Skip; Drain(); b -> Skip; }\n\
             proc Drain() { poll -> Skip; [g] fwd -> Drain() [] [h] Drain() default Skip; }",
        )
        .is_ok());
    }

    #[test]
    fn receive_under_default_is_rejected() {
        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { [b] c?x -> Skip default a -> Skip; }",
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
             @bind(microkit.notified) proc Notified() { c?x -> Skip [] d?y -> Skip; }",
        )
        .is_ok());
    }

    /// The receive-headed check over one program `p`.
    fn heads(fi: &str) -> Result<(), Diagnostics> {
        // `q` only sends, so no handler of its own could be receive-headed:
        // it binds nothing, and the check has only `p` to look at.
        let (tenv, bodies, _) =
            built(PD, &[("p", &format!("{fi}\n{DECLS}")), ("q", "")]).expect("builds");
        check_recv_headed(&tenv, &bodies)
    }

    #[test]
    fn notified_must_be_receive_headed() {
        const INIT: &str = "@bind(microkit.init) proc Init() { Skip; }\n";
        for body in [
            "Skip;",
            "a -> c?x -> Notified();",
            "[g] c?x -> Notified();",
            "c?x -> Notified() default Skip;",
            "Step(); c?x -> Notified();",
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
            "c?x -> Notified();",
            "y: int; c?x -> Notified();",
            "c?x -> a -> Skip [] d?y -> Skip; Notified();",
            "Loop();",
            "irq?7 -> Notified();",
        ] {
            assert!(
                heads(&format!(
                    "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\nproc Loop() {{ c?x -> Loop(); }}"
                ))
                .is_ok(),
                "{body}"
            );
        }
    }

    #[test]
    fn wf2_accepts_acyclic_graphs() {
        for src in [
            "ProtectionDomain A(10);",
            "ProtectionDomain A(10); ProtectionDomain B(20);",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C;",
            // D is isolated.
            "ProtectionDomain A(10); ProtectionDomain B(20);
             ProtectionDomain C(30); ProtectionDomain D(40);
             Chan ab = A --> B; Chan bc = B --> C;",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan ac = A --> C;",
            "ProtectionDomain A(10); ProtectionDomain B(20); Sync Chan ab = A --> B;",
            // Parallel channels are one edge.
            "ProtectionDomain A(10); ProtectionDomain B(20);
             Chan c1 = A --> B; Chan c2 = A --> B;",
        ] {
            assert!(wf2(src).is_ok(), "{src}");
        }
    }

    #[test]
    fn wf2_rejects_cycles() {
        for src in [
            "ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A <-> B;",
            "ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A --> B; Chan ba = B --> A;",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C; Chan ca = C --> A;",
            // Mixed kinds; A outranks B so `resolve` accepts the sync channel.
            "ProtectionDomain A(30); ProtectionDomain B(20);
             Chan async_ab = A --> B; Sync Chan sync_ba = B --> A;",
        ] {
            assert!(wf2(src).is_err(), "{src}");
        }
    }

    #[test]
    fn error_message_names_pds_and_channel() {
        let err = wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan my_chan = A <-> B;")
        .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains('A'), "expected PD 'A' in message: {msg}");
        assert!(msg.contains('B'), "expected PD 'B' in message: {msg}");
        assert!(
            msg.contains("my_chan"),
            "expected channel name in message: {msg}"
        );
    }
}
