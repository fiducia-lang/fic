//! **Wf2** (`WellFormed.lean`'s `dependsOn`): the channel dependency graph is
//! acyclic, as [`check_wf2`].
//!
//! An edge `r → s` means PD `r` receives from PD `s`, so waits for it; a cycle
//! is a circular wait, a deadlock by construction. A unidirectional channel
//! gives one edge, receiver → sender; `AsyncBi` gives both, so every
//! bidirectional channel fails Wf2. Parallel channels between one ordered pair
//! are one edge: dependency is a relation.
//!
//! One kind of cycle is allowed: one whose every edge is of the queues of
//! conveyors and of nothing else. Its protection domains do wait on each
//! other, but a fixed set of buffers goes round each conveyor, so one of
//! them always has a buffer to act on. The queues need not be of one
//! conveyor: a protection domain on two waits for a buffer on either. A
//! cycle with an edge that is no queue, or that an ordinary channel could
//! close as well, is still reported.
//!
//! Each cycle is found once, by a DFS from its least PD that enters only
//! greater PDs: O(n · (n + E)), ample at embedded scale; Johnson's algorithm
//! if graphs grow.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::ChannelKind;
use crate::base::{ChanId, Idx};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::TyEnv;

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
/// use fic::ast::RawAst;
/// use fic::foreign::ForeignModules;
/// use fic::parser::parse_system;
/// use fic::wfcheck::check_wf2;
///
/// // The check reads the typed tree; the system's declarations type it,
/// // whatever the programs do.
/// let wf2 = |src: &str| {
///     let system = parse_system(src).unwrap();
///     // One program per protection domain, by position; empty `.fi`s here.
///     let programs = system.protection_domains.iter()
///         .map(|_| fic::parser::parse_program("").unwrap())
///         .collect();
///     let rawast = RawAst { system, programs };
///     let (env, tenv) = fic::frontend::data_layer(&rawast).unwrap();
///     let (rast, _) = fic::rast::build(&rawast, env, &mut ForeignModules::new()).unwrap();
///     let (tast, _) = fic::tast::build(rast, tenv).unwrap();
///     check_wf2(&tast.tenv)
/// };
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A --> B;").is_ok());
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A <-> B;").is_err());
/// ```
pub fn check_wf2(tenv: &TyEnv) -> Result<(), Diagnostics> {
    // `adj[r][s]`: the first channel on which `r` receives from `s`, an
    // ordinary one if there is one. `classes[r][s]`: what the channels of
    // that edge are, `None` for an ordinary channel and its conveyor for a
    // queue.
    let n = tenv.pds.len();
    let mut adj: Vec<BTreeMap<usize, ChanId>> = vec![BTreeMap::new(); n];
    let mut classes: Vec<BTreeMap<usize, BTreeSet<Option<usize>>>> = vec![BTreeMap::new(); n];
    let mut edge = |r: usize, s: usize, id: ChanId| {
        let class = tenv.conveyors.of(id);
        if class.is_none()
            && adj[r]
                .get(&s)
                .is_some_and(|&c| tenv.conveyors.of(c).is_some())
        {
            adj[r].insert(s, id);
        }
        adj[r].entry(s).or_insert(id);
        classes[r].entry(s).or_default().insert(class);
    };
    for (id, ch) in tenv.chans.iter_enumerated() {
        let (s, r) = (ch.sender.pd.index(), ch.receiver.pd.index());
        edge(r, s, id);
        if ch.kind == ChannelKind::AsyncBi {
            edge(s, r, id);
        }
    }

    let mut cycles = Vec::new();
    for start in 0..adj.len() {
        cycles_from(&adj, &mut vec![start], &mut Vec::new(), &mut cycles);
    }
    // A cycle round conveyors: every edge is of queues only.
    cycles.retain(|(pds, _)| {
        !pds.iter().enumerate().all(|(i, &r)| {
            classes[r][&pds[(i + 1) % pds.len()]]
                .iter()
                .all(Option::is_some)
        })
    });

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

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::tast::env::built;

    fn wf2(src: &str) -> Result<(), Diagnostics> {
        let (tast, _) = built(src, &[]).expect("builds");
        check_wf2(&tast.tenv)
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

    /// A ring of two queues between A and B, as a conveyor, then `more`.
    fn ring(more: &str) -> Result<(), Diagnostics> {
        let src = format!(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             MemoryRegion r1(0x1000); MemoryRegion r2(0x1000);
             Chan ab = A --> B via r1<uint64>; Chan ba = B --> A via r2<uint64>;
             belt out = {{ ab }}; belt back = {{ ba }}; Conveyor v = {{ out, back }};
             {more}"
        );
        let system = crate::parser::parse_system(&src).expect("parses");
        let (mut tast, _) = built(&src, &[]).expect("builds");
        tast.tenv.conveyors =
            crate::wfcheck::check_conveyors(&system, &tast.tenv).expect("a conveyor");
        check_wf2(&tast.tenv)
    }

    #[test]
    fn wf2_accepts_a_cycle_round_a_conveyor() {
        assert!(ring("").is_ok());
        // A channel that closes no cycle changes nothing.
        assert!(ring("Chan bc = B --> C;").is_ok());
    }

    /// A, B and C in a triangle, a conveyor of two queues along each side:
    /// the cycle A, B, C takes one queue of each.
    #[test]
    fn wf2_accepts_a_cycle_through_several_conveyors() {
        let mut src =
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);".to_owned();
        for (x, y) in [("A", "B"), ("B", "C"), ("C", "A")] {
            for (s, r) in [(x, y), (y, x)] {
                write!(
                    src,
                    "MemoryRegion r{s}{r}(0x1000); Chan {s}{r} = {s} --> {r} via r{s}{r}<uint64>;
                     belt b{s}{r} = {{ {s}{r} }};"
                )
                .unwrap();
            }
            write!(src, "Conveyor v{x}{y} = {{ b{x}{y}, b{y}{x} }};").unwrap();
        }
        let system = crate::parser::parse_system(&src).expect("parses");
        let (mut tast, _) = built(&src, &[]).expect("builds");
        tast.tenv.conveyors =
            crate::wfcheck::check_conveyors(&system, &tast.tenv).expect("three conveyors");
        assert!(check_wf2(&tast.tenv).is_ok());
    }

    #[test]
    fn wf2_rejects_a_cycle_with_an_ordinary_channel() {
        // An ordinary channel beside a queue closes the cycle as well.
        assert!(ring("Chan ping = A --> B;").is_err());
        // Through C and back: the queue `ab`, then two ordinary channels.
        assert!(ring("Chan bc = B --> C; Chan ca = C --> A;").is_err());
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
