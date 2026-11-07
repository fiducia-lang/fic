//! **Wf2** (`WellFormed.lean`'s `dependsOn`): the channel dependency graph is
//! acyclic, as [`check_wf2`].
//!
//! An edge `r → s` means PD `r` receives from PD `s`, so waits for it; a cycle
//! is a circular wait, a deadlock by construction. A unidirectional channel
//! gives one edge, receiver → sender; `AsyncBi` gives both, so every
//! bidirectional channel fails Wf2. Parallel channels between one ordered pair
//! are one edge: dependency is a relation.
//!
//! Each cycle is found once, by a DFS from its least PD that enters only
//! greater PDs: O(n · (n + E)), ample at embedded scale; Johnson's algorithm
//! if graphs grow.

use std::collections::BTreeMap;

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

#[cfg(test)]
mod tests {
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
