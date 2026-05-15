//! Well-typedness checks for `CoreFi` programs.
//!
//! This module implements the structural well-typedness conditions from the `CoreFi` paper
//! (§6.1, Definition 6.1). Currently only **WF2** is implemented; WF1 and WF3 are deferred.
//!
//! ## WF2 — Acyclic channel dependency graph
//!
//! The *channel dependency graph* `G = (P, { (p_r(c), p_s(c)) | c ∈ C })` must be acyclic.
//! An edge `(p, q)` means PD `p` (receiver) must wait for PD `q` (sender) to act first.
//! A cycle in this graph is a circular-wait condition — a deadlock by construction.
//!
//! Edge construction:
//! - `SyncUni` / `AsyncUni` (`A --> B`): one edge `pd_b → pd_a` (receiver waits for sender).
//! - `AsyncBi` (`A <-> B`): two edges (`pd_a → pd_b` and `pd_b → pd_a`), making every
//!   bidirectional channel a 2-cycle that fails WF2.
//!
//! Multiple channels between the same ordered pair are collapsed to a single edge
//! (dependency is a relation, not a multigraph — matching the Lean mechanisation in
//! `Lean4Corefi/CoreFi/WellTyped.lean`, specifically `dependsOn` (line ~80) and
//! `Wf2` (line ~95) in the `WellTyped` namespace).
//!
//! ## Algorithm
//!
//! Depth-first search with cycle reporting. All elementary cycles are enumerated,
//! canonicalised by rotating so the minimum-index PD appears first, and deduplicated.
//! Complexity: O(n + E + C·k) where n = number of PDs, E = number of dependency edges,
//! C = number of elementary cycles, and k = average cycle length. At embedded-system
//! scales (typically n ≤ 20, E ≤ 50) this is well within budget; the DFS start-node
//! loop is the only place to substitute Johnson's full algorithm if graphs ever grow.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::{ChannelKind, Declaration, System};

/// Check WF2: the channel dependency graph must be acyclic.
///
/// Returns `Ok(())` if the system satisfies WF2. Returns `Err(Diagnostics)` with
/// one diagnostic per unique cycle found, naming the PDs and channels involved.
///
/// # Examples
///
/// An acyclic topology (data-diode style A→B→C) passes:
///
/// ```
/// use fic::parser::parse_system;
/// use fic::welltyped::check_wf2;
///
/// let src = r#"
///     ProtectionDomain A(10);
///     ProtectionDomain B(20);
///     ProtectionDomain C(30);
///     Chan ab = A --> B;
///     Chan bc = B --> C;
/// "#;
/// let system = parse_system(src).unwrap();
/// assert!(check_wf2(&system).is_ok());
/// ```
///
/// A bidirectional channel produces a 2-cycle and fails:
///
/// ```
/// use fic::parser::parse_system;
/// use fic::welltyped::check_wf2;
///
/// let src = r#"
///     ProtectionDomain A(10);
///     ProtectionDomain B(20);
///     Chan ab = A <-> B;
/// "#;
/// let system = parse_system(src).unwrap();
/// assert!(check_wf2(&system).is_err());
/// ```
pub fn check_wf2(system: &System) -> Result<(), Diagnostics> {
    // --- 1. Collect all channels ---
    let channels: Vec<_> = system
        .declarations
        .iter()
        .filter_map(|d| {
            if let Declaration::Channel(ch) = d {
                Some(ch)
            } else {
                None
            }
        })
        .collect();

    if channels.is_empty() {
        return Ok(());
    }

    // --- 2. Assign stable indices to PD names ---
    let mut pd_index: HashMap<&str, usize> = HashMap::new();
    let mut pd_names: Vec<&str> = Vec::new();

    // Collect PDs in declaration order for deterministic output.
    for decl in &system.declarations {
        if let Declaration::ProtectionDomain(pd) = decl {
            if !pd_index.contains_key(pd.name.as_str()) {
                pd_index.insert(pd.name.as_str(), pd_names.len());
                pd_names.push(pd.name.as_str());
            }
        }
    }

    let n = pd_names.len();
    if n == 0 {
        return Ok(());
    }

    // --- 3. Build adjacency set: receiver → sender edges ---
    // adj[u] = set of (v, channel_name) where u depends on v.
    // Use BTreeSet for deterministic iteration order in cycle reporting.
    let mut adj: Vec<BTreeSet<(usize, &str)>> = vec![BTreeSet::new(); n];

    for ch in &channels {
        // Skip channels whose PDs weren't declared (validate catches that separately).
        let Some(&a) = pd_index.get(ch.pd_a.as_str()) else {
            continue;
        };
        let Some(&b) = pd_index.get(ch.pd_b.as_str()) else {
            continue;
        };

        match ch.kind {
            // Unidirectional: pd_a is sender, pd_b is receiver.
            // Edge: receiver (pd_b) → sender (pd_a).
            ChannelKind::SyncUni | ChannelKind::AsyncUni => {
                adj[b].insert((a, ch.name.as_str()));
            }
            // Bidirectional: both PDs are sender and receiver.
            // Two edges: pd_b → pd_a and pd_a → pd_b.
            ChannelKind::AsyncBi => {
                adj[b].insert((a, ch.name.as_str()));
                adj[a].insert((b, ch.name.as_str()));
            }
        }
    }

    // --- 4. Enumerate all elementary cycles via DFS ---
    // For each start node, DFS only explores nodes with index ≥ start to avoid
    // duplicate cycles (Johnson's optimisation adapted for the simple case).
    // See module doc for complexity; substitute Johnson's full algorithm here if n grows.
    let mut seen_cycles: HashSet<Vec<usize>> = HashSet::new();
    let mut all_cycles: Vec<(Vec<usize>, Vec<&str>)> = Vec::new(); // (pd_indices, channel_names)

    for start in 0..n {
        let mut path_nodes: Vec<usize> = vec![start];
        let mut path_edges: Vec<&str> = Vec::new();
        let mut visited: Vec<bool> = vec![false; n];
        visited[start] = true;

        dfs(
            start,
            start,
            &adj,
            &mut path_nodes,
            &mut path_edges,
            &mut visited,
            &mut seen_cycles,
            &mut all_cycles,
        );
    }

    if all_cycles.is_empty() {
        return Ok(());
    }

    // --- 5. Emit one diagnostic per cycle ---
    let mut errors: Vec<Diagnostic> = Vec::new();

    for (cycle_pds, cycle_chans) in &all_cycles {
        // Build the cycle description: "PdA → PdB → PdC → PdA (via channels: c1, c2, c3)"
        let pd_path: Vec<&str> = cycle_pds.iter().map(|&i| pd_names[i]).collect();
        let chan_list = cycle_chans.join(", ");

        let msg = format!(
            "WF2 violation: channel dependency graph contains a cycle: {} → {} (via channel{}: {})",
            pd_path.join(" → "),
            pd_names[cycle_pds[0]], // close the loop
            if cycle_chans.len() == 1 { "" } else { "s" },
            chan_list,
        );

        // Anchor the diagnostic to the first channel in the cycle.
        // TODO: extend `Diagnostic` with multi-annotation support so all channels
        // in the cycle can be highlighted (requires `annotate-snippets` multi-span
        // and a `Diagnostic::with_secondary_spans` API).
        let span = channels
            .iter()
            .find(|ch| ch.name == cycle_chans[0])
            .map(|ch| ch.span.clone())
            .unwrap_or(0..0);

        errors.push(Diagnostic::at(msg, span, system.filename.clone()));
    }

    let mut diags = Diagnostics(errors);
    diags.resolve_sources();
    Err(diags)
}

/// DFS helper: explore from `current` looking for a back-edge to `start`.
///
/// Only explores nodes with index ≥ `start` to enumerate each cycle once
/// (the cycle is counted from its minimum-index node as the root).
#[allow(clippy::too_many_arguments)]
fn dfs<'s>(
    start: usize,
    current: usize,
    adj: &[BTreeSet<(usize, &'s str)>],
    path_nodes: &mut Vec<usize>,
    path_edges: &mut Vec<&'s str>,
    visited: &mut Vec<bool>,
    seen_cycles: &mut HashSet<Vec<usize>>,
    all_cycles: &mut Vec<(Vec<usize>, Vec<&'s str>)>,
) {
    for &(next, edge_label) in &adj[current] {
        if next == start {
            // Found a cycle back to the start node.
            // Canonicalise by rotating so the minimum PD index is first.
            let mut cycle = path_nodes.clone();
            let min_pos = cycle
                .iter()
                .enumerate()
                .min_by_key(|&(_, &v)| v)
                .map_or(0, |(i, _)| i);
            cycle.rotate_left(min_pos);

            if seen_cycles.insert(cycle.clone()) {
                // Rotate edges to match the rotated node order.
                let mut edges = path_edges.clone();
                edges.push(edge_label);
                edges.rotate_left(min_pos);
                all_cycles.push((cycle, edges));
            }
        } else if next > start && !visited[next] {
            // Only explore nodes with index > start to avoid counting the same
            // cycle from multiple starting points.
            visited[next] = true;
            path_nodes.push(next);
            path_edges.push(edge_label);

            dfs(
                start,
                next,
                adj,
                path_nodes,
                path_edges,
                visited,
                seen_cycles,
                all_cycles,
            );

            path_nodes.pop();
            path_edges.pop();
            visited[next] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    fn sys(src: &str) -> System {
        parse_system(src).expect("parse failed in test")
    }

    // --- Passing cases ---

    #[test]
    fn acyclic_linear() {
        // A --> B --> C: two edges, no cycle.
        let s = sys(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C;",
        );
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn single_pd_no_channels() {
        let s = sys("ProtectionDomain A(10);");
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn isolated_pd_with_channels_elsewhere() {
        // D has no channels; the rest form a linear chain.
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             ProtectionDomain C(30); ProtectionDomain D(40);
             Chan ab = A --> B; Chan bc = B --> C;");
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn no_channels() {
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);");
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn fan_out_acyclic() {
        // A --> B and A --> C: no cycle.
        let s = sys(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan ac = A --> C;",
        );
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn sync_uni_acyclic() {
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Sync Chan ab = A --> B;");
        assert!(check_wf2(&s).is_ok());
    }

    // --- Failing cases ---

    #[test]
    fn bidir_channel_is_two_cycle() {
        // A <-> B produces edges A→B and B→A — a 2-cycle.
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A <-> B;");
        assert!(check_wf2(&s).is_err());
    }

    #[test]
    fn two_async_uni_back_to_back_cycle() {
        // A --> B and B --> A: 2-cycle via two unidirectional channels.
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A --> B; Chan ba = B --> A;");
        assert!(check_wf2(&s).is_err());
    }

    #[test]
    fn three_pd_cycle() {
        // A --> B --> C --> A.
        let s = sys(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C; Chan ca = C --> A;",
        );
        assert!(check_wf2(&s).is_err());
    }

    #[test]
    fn mixed_sync_async_cycle() {
        // One async A --> B and one sync B --> A: 2-cycle mixing channel kinds.
        // Mirrors the worked example in the Lean mechanisation (WellTyped.lean §Wf2 doc).
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan async_ab = A --> B;
             Sync Chan sync_ba = B --> A;");
        assert!(check_wf2(&s).is_err());
    }

    #[test]
    fn multiple_channels_same_pair_still_one_edge() {
        // Two channels in the same direction between A and B are a single dependency edge.
        // B --> A twice: B still depends on A once; no cycle.
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan c1 = A --> B; Chan c2 = A --> B;");
        assert!(check_wf2(&s).is_ok());
    }

    #[test]
    fn symmetric_philosophers_three() {
        // Models the symmetric 3-philosopher deadlock.
        //
        // Each Phil[i] waits to RECEIVE the right fork from Fork[(i+1)%3],
        // and each Fork[j] waits to RECEIVE a release signal from Phil[j].
        // This creates the cycle:
        //   Phil0 → Fork1 → Phil1 → Fork2 → Phil2 → Fork0 → Phil0
        //
        // Channels:
        //   right[i] = Fork[(i+1)%3] --> Phil[i]  (Phil[i] receives: Phil[i] → Fork[(i+1)%3])
        //   release[j] = Phil[j] --> Fork[j]       (Fork[j] receives: Fork[j] → Phil[j])
        let s = sys("ProtectionDomain Phil0(10); ProtectionDomain Fork0(11);
             ProtectionDomain Phil1(20); ProtectionDomain Fork1(21);
             ProtectionDomain Phil2(30); ProtectionDomain Fork2(31);
             Chan right0   = Fork1 --> Phil0;
             Chan right1   = Fork2 --> Phil1;
             Chan right2   = Fork0 --> Phil2;
             Chan release0 = Phil0 --> Fork0;
             Chan release1 = Phil1 --> Fork1;
             Chan release2 = Phil2 --> Fork2;");
        // Cycle: Phil0 → Fork1 → Phil1 → Fork2 → Phil2 → Fork0 → Phil0
        assert!(check_wf2(&s).is_err());
    }

    #[test]
    fn error_message_names_pds_and_channel() {
        let s = sys("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan my_chan = A <-> B;");
        let err = check_wf2(&s).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("A"), "expected PD 'A' in message: {msg}");
        assert!(msg.contains("B"), "expected PD 'B' in message: {msg}");
        assert!(
            msg.contains("my_chan"),
            "expected channel name in message: {msg}"
        );
    }
}
