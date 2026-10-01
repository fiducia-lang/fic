//! Well-typedness checks for `CoreFi` programs.
//!
//! This module implements the structural well-typedness conditions from the `CoreFi` paper
//! (§6.1, Definition 6.1): **WF2**, and of the process-body conditions of the Lean
//! formalisation those the Ccfg lowering and its backends rely on — `tailRec`
//! ([`check_tail_rec`]) and `defaultRecvFree` ([`check_default_recv_free`]) from
//! `WellFormed.lean`, `recvHeaded` ([`check_recv_headed`]) from `Microkit.lean`. WF1 and
//! the rest of WF3 are deferred.
//!
//! ## WF2 — Acyclic channel dependency graph
//!
//! The *channel dependency graph* `G = (P, { (p_r(c), p_s(c)) | c ∈ C })` must be acyclic.
//! An edge `(p, q)` means PD `p` (receiver) must wait for PD `q` (sender) to act first.
//! A cycle in this graph is a circular-wait condition — a deadlock by construction.
//!
//! Edge construction:
//! - `SyncUni` / `AsyncUni` (`A --> B`): one edge `pd_b → pd_a` (receiver waits for sender).
//! - `AsyncBi` (`A <-> B`): two edges (`pd_b → pd_a` and `pd_a → pd_b`), making every
//!   bidirectional channel a 2-cycle that fails WF2.
//!
//! Multiple channels between the same ordered pair are collapsed to a single edge
//! (dependency is a relation, not a multigraph — matching the Lean mechanisation in
//! `Lean4Corefi/CoreFi/WellTyped.lean`, specifically `dependsOn` (line ~80) and
//! `Wf2` (line ~95) in the `WellTyped` namespace).
//!
//! ## Algorithm
//!
//! Depth-first search with cycle reporting. For each start node `s`, back-edges that
//! return to `s` are recorded as cycles; intermediate edges only follow nodes with
//! index strictly greater than `s`. This means every cycle is discovered exactly
//! once — rooted at its minimum-index node — with no rotation or deduplication needed.
//! Complexity: O(n · (n + E)) where n = number of PDs and E = number of dependency
//! edges. At embedded-system scales (typically n ≤ 20, E ≤ 50) this is well within
//! budget; substitute Johnson's algorithm here if graphs ever grow substantially.

use std::collections::BTreeMap;

use crate::ast::{ChannelKind, CommKind, Event, IrqKind, Process};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::layout::VaddrLayout;
use crate::platform::microkit::EntryPoints;
use crate::symtab::{ProgramScope, SymbolTable};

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
/// use fic::ast::Fiducia;
/// use fic::foreign::ForeignModules;
/// use fic::pass::resolve::resolve;
/// use fic::pass::symtab::build as build_symtab;
/// use fic::pass::layout::layout;
/// use fic::pass::welltyped::check_wf2;
///
/// let src = r#"
///     ProtectionDomain A(10);
///     ProtectionDomain B(20);
///     ProtectionDomain C(30);
///     Chan ab = A --> B;
///     Chan bc = B --> C;
/// "#;
/// let system = parse_system(src).unwrap();
/// let fiducia = Fiducia { system, programs: Vec::new() };
/// let symtab = build_symtab(&fiducia, ForeignModules::none()).unwrap();
/// resolve(&symtab).unwrap();
/// let layout = layout(&symtab).unwrap();
/// assert!(check_wf2(&symtab, &layout).is_ok());
/// ```
///
/// A bidirectional channel produces a 2-cycle and fails:
///
/// ```
/// use fic::parser::parse_system;
/// use fic::ast::Fiducia;
/// use fic::foreign::ForeignModules;
/// use fic::pass::resolve::resolve;
/// use fic::pass::symtab::build as build_symtab;
/// use fic::pass::layout::layout;
/// use fic::pass::welltyped::check_wf2;
///
/// let src = r#"
///     ProtectionDomain A(10);
///     ProtectionDomain B(20);
///     Chan ab = A <-> B;
/// "#;
/// let system = parse_system(src).unwrap();
/// let fiducia = Fiducia { system, programs: Vec::new() };
/// let symtab = build_symtab(&fiducia, ForeignModules::none()).unwrap();
/// resolve(&symtab).unwrap();
/// let layout = layout(&symtab).unwrap();
/// assert!(check_wf2(&symtab, &layout).is_err());
/// ```
pub fn check_wf2(table: &SymbolTable<'_>, layout: &VaddrLayout) -> Result<(), Diagnostics> {
    let system = table.system();
    // --- 1. PD names/index and channels in declaration order (from `VaddrLayout`) ---
    let pd_names = &layout.pd_names;
    let pd_index = &layout.pd_index;
    let channels = &layout.channels;

    if channels.is_empty() {
        return Ok(());
    }

    let n = pd_names.len();
    if n == 0 {
        return Ok(());
    }

    // --- 3. Build adjacency map: receiver → sender edges ---
    // adj[u][v] = representative channel name for the u → v edge (u depends on v).
    // BTreeMap gives deterministic (sorted) iteration and collapses parallel channels
    // between the same PD pair to a single edge, matching the `dependsOn` relation.
    let mut adj: Vec<BTreeMap<usize, &str>> = vec![BTreeMap::new(); n];

    for ch in channels {
        // Skip channels whose PDs weren't declared (validate catches that separately).
        let Some(&a) = pd_index.get(ch.sender.as_str()) else {
            continue;
        };
        let Some(&b) = pd_index.get(ch.receiver.as_str()) else {
            continue;
        };

        match ch.kind {
            // Unidirectional: pd_a is sender, pd_b is receiver.
            // Edge: receiver (pd_b) → sender (pd_a).
            ChannelKind::SyncUni | ChannelKind::AsyncUni => {
                adj[b].entry(a).or_insert(ch.name.as_str());
            }
            // Bidirectional: both PDs are sender and receiver.
            // Two edges: pd_b → pd_a and pd_a → pd_b.
            ChannelKind::AsyncBi => {
                adj[b].entry(a).or_insert(ch.name.as_str());
                adj[a].entry(b).or_insert(ch.name.as_str());
            }
        }
    }

    // --- 4. Enumerate all elementary cycles via DFS ---
    // For each start node, DFS only explores nodes with index > start (strict).
    // This guarantees each cycle is found exactly once, rooted at its minimum-index node.
    // See module doc for complexity; substitute Johnson's full algorithm here if n grows.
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
        let span = system
            .chans
            .get(cycle_chans[0])
            .map(|ch| ch.span.clone())
            .unwrap_or(0..0);

        errors.push(Diagnostic::at(msg, span, system.ast().filename.clone()));
    }

    let mut diags = Diagnostics(errors);
    diags.resolve_sources();
    Err(diags)
}

/// DFS helper: explore from `current` looking for a back-edge to `start`.
///
/// Recurses only into nodes with index > `start` (strict); records a cycle
/// when a back-edge directly to `start` is found. Each cycle is therefore
/// reported exactly once — rooted at its minimum-index node.
fn dfs<'s>(
    start: usize,
    current: usize,
    adj: &[BTreeMap<usize, &'s str>],
    path_nodes: &mut Vec<usize>,
    path_edges: &mut Vec<&'s str>,
    visited: &mut Vec<bool>,
    all_cycles: &mut Vec<(Vec<usize>, Vec<&'s str>)>,
) {
    for (&next, &edge_label) in &adj[current] {
        if next == start {
            // Back-edge to start: record the cycle.
            let mut edges = path_edges.clone();
            edges.push(edge_label);
            all_cycles.push((path_nodes.clone(), edges));
        } else if next > start && !visited[next] {
            visited[next] = true;
            path_nodes.push(next);
            path_edges.push(edge_label);

            dfs(
                start, next, adj, path_nodes, path_edges, visited, all_cycles,
            );

            path_nodes.pop();
            path_edges.pop();
            visited[next] = false;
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
pub fn check_tail_rec(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (_, scope) in table.programs() {
        let program = scope.program();
        let file = &program.ast().filename;
        for entry in program.processes.iter().filter(|p| !p.binds.is_empty()) {
            let mut open = vec![(entry.name.as_str(), false)];
            tail_rec(&entry.body, &mut open, program, file, &mut errors);
        }
    }
    Diagnostics::finish(errors, ())
}

/// `open`: the processes whose bodies enclose `term`, each with whether a
/// reference to it here would be non-tail.
fn tail_rec<'s>(
    term: &'s Process,
    open: &mut Vec<(&'s str, bool)>,
    program: &ProgramScope<'s>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    match term {
        Process::Skip | Process::Div | Process::Decl(_) => {}
        Process::ProcessRef { name, span, .. } => {
            if let Some((_, non_tail)) = open.iter().find(|(n, _)| n == name) {
                if *non_tail {
                    let inside = open.last().map_or("", |(n, _)| n);
                    errors.push(Diagnostic::at(
                        format!(
                            "process `{name}` is referenced in non-tail position inside `{inside}` — its continuation would need a return stack"
                        ),
                        span.clone(),
                        file.to_owned(),
                    ));
                }
            } else if let Some(decl) = program.processes.get(name) {
                open.push((name, false));
                tail_rec(&decl.body, open, program, file, errors);
                open.pop();
            }
        }
        Process::Prefix(_, rest) | Process::Guard(_, rest) => {
            tail_rec(rest, open, program, file, errors);
        }
        Process::Seq(parts) => {
            let last = parts.len().saturating_sub(1);
            for (i, part) in parts.iter().enumerate() {
                if i == last {
                    tail_rec(part, open, program, file, errors);
                } else {
                    let mut closed: Vec<_> = open.iter().map(|(n, _)| (*n, true)).collect();
                    tail_rec(part, &mut closed, program, file, errors);
                }
            }
        }
        Process::Choice { branches, default } => {
            for branch in branches.iter().chain(default.as_deref()) {
                tail_rec(branch, open, program, file, errors);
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
pub fn check_default_recv_free(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (_, scope) in table.programs() {
        let program = scope.program();
        let file = &program.ast().filename;
        for decl in program.processes.iter() {
            default_recv_free(&decl.body, &decl.name, &decl.span, file, &mut errors);
        }
    }
    Diagnostics::finish(errors, ())
}

fn default_recv_free(
    term: &Process,
    inside: &str,
    decl_span: &std::ops::Range<usize>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    match term {
        Process::Skip | Process::Div | Process::Decl(_) | Process::ProcessRef { .. } => {}
        Process::Prefix(_, rest) | Process::Guard(_, rest) => {
            default_recv_free(rest, inside, decl_span, file, errors);
        }
        Process::Seq(parts) => {
            for part in parts {
                default_recv_free(part, inside, decl_span, file, errors);
            }
        }
        Process::Choice { branches, default } => {
            if default.is_some() {
                for leaf in branches.iter().flat_map(branch_leaves) {
                    let (chan, span) = match leaf {
                        Process::Prefix(
                            Event::CMEvent {
                                channel,
                                kind: CommKind::Recv { .. },
                                span,
                            },
                            _,
                        ) => (channel.clone(), span.clone()),
                        Process::Prefix(
                            Event::IEVENT {
                                irq,
                                kind: IrqKind::Await,
                            },
                            _,
                        ) => (format!("irq {irq}"), decl_span.clone()),
                        _ => continue,
                    };
                    errors.push(Diagnostic::at(
                        format!(
                            "process `{inside}`: a branch of a `default` choice may not begin with a receive (`{chan}?…`) — the default's guard cannot see an empty buffer"
                        ),
                        span,
                        file.to_owned(),
                    ));
                }
            }
            for branch in branches.iter().chain(default.as_deref()) {
                default_recv_free(branch, inside, decl_span, file, errors);
            }
        }
    }
}

/// The leaves of a branch under the ⊤-guard convention (`branchesOf`):
/// through guards and nested plain choices.
fn branch_leaves(branch: &Process) -> Vec<&Process> {
    match branch {
        Process::Guard(_, inner) => branch_leaves(inner),
        Process::Choice {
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
pub fn check_recv_headed(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, scope) in table.programs() {
        let program = scope.program();
        let file = &program.ast().filename;
        // An unbound entry point is the backend's diagnostic, not this one's.
        let Ok(entries) = EntryPoints::resolve(pd, program.ast()) else {
            continue;
        };
        let notified = entries.notified;
        let mut visiting = vec![notified.name.as_str()];
        if !recv_headed(&notified.body, program, &mut visiting) {
            errors.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with a receive (`c?x`) or an IRQ await (`irq?N`) — the kernel invokes it for a message",
                    notified.name
                ),
                notified.span.clone(),
                file.to_owned(),
            ));
        }
    }
    Diagnostics::finish(errors, ())
}

/// `visiting`: the processes whose bodies are being unfolded, so a
/// reference back to one of them is not unfolded again.
fn recv_headed<'s>(
    term: &'s Process,
    program: &ProgramScope<'s>,
    visiting: &mut Vec<&'s str>,
) -> bool {
    match term {
        Process::Prefix(
            Event::CMEvent {
                kind: CommKind::Recv { .. },
                ..
            }
            | Event::IEVENT {
                kind: IrqKind::Await,
                ..
            },
            _,
        ) => true,
        Process::Choice {
            branches,
            default: None,
        } => branches.iter().all(|b| recv_headed(b, program, visiting)),
        // Declarations are not steps: the head is the first step after them.
        Process::Seq(parts) => parts
            .iter()
            .find(|p| !matches!(p, Process::Decl(_)))
            .is_some_and(|first| recv_headed(first, program, visiting)),
        Process::ProcessRef { name, .. } => {
            if visiting.contains(&name.as_str()) {
                return false;
            }
            match program.processes.get(name) {
                Some(decl) => {
                    visiting.push(name);
                    let headed = recv_headed(&decl.body, program, visiting);
                    visiting.pop();
                    headed
                }
                None => false,
            }
        }
        Process::Skip
        | Process::Div
        | Process::Decl(_)
        | Process::Prefix(..)
        | Process::Guard(..)
        | Process::Choice { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Fiducia;
    use crate::foreign::ForeignModules;
    use crate::parser::parse_system;
    use crate::pass::layout::layout;
    use crate::pass::resolve::resolve;
    use crate::pass::symtab::build as build_symtab;

    fn wf2(src: &str) -> Result<(), Diagnostics> {
        let system = parse_system(src).expect("parse failed in test");
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let symtab =
            build_symtab(&fiducia, ForeignModules::none()).expect("resolve failed in test");
        resolve(&symtab).expect("resolve failed in test");
        let layout = layout(&symtab).expect("layout failed in test");
        check_wf2(&symtab, &layout)
    }

    /// Both process-body checks over one program.
    fn bodies(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        use crate::ast::PdProgram;
        use crate::parser::parse_program;

        let system = parse_system(fis).expect("fis parses");
        let mut program = parse_program(fi).expect("fi parses");
        program.filename = "p.fi".to_owned();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "p".to_owned(),
                program,
            }],
        };
        let symtab = build_symtab(&fiducia, ForeignModules::none()).expect("no duplicates");
        check_tail_rec(&symtab)?;
        check_default_recv_free(&symtab)
    }

    const PD: &str =
        "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan c = q --> p;\nChan d = q --> p;";

    #[test]
    fn non_tail_reference_to_an_open_process_is_rejected() {
        let err = bodies(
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

        let err = bodies(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c?x -> Notified(); a -> Skip; }",
        )
        .unwrap_err();
        assert!(err.0[0]
            .message()
            .contains("`Notified` is referenced in non-tail position"));

        // A helper inlined in non-tail position may not reach back to the entry.
        let err = bodies(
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
        assert!(bodies(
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
        let err = bodies(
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
        assert!(bodies(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c?x -> Skip [] d?y -> Skip; }",
        )
        .is_ok());
    }

    /// The receive-headed check over one program.
    fn heads(fi: &str) -> Result<(), Diagnostics> {
        use crate::ast::PdProgram;
        use crate::parser::parse_program;

        let system = parse_system(PD).expect("fis parses");
        let mut program = parse_program(fi).expect("fi parses");
        program.filename = "p.fi".to_owned();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "p".to_owned(),
                program,
            }],
        };
        let symtab = build_symtab(&fiducia, ForeignModules::none()).expect("no duplicates");
        check_recv_headed(&symtab)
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
            "x: int; c?x -> Notified();",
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

    // --- Passing cases ---

    #[test]
    fn acyclic_linear() {
        // A --> B --> C: two edges, no cycle.
        assert!(wf2(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C;",
        )
        .is_ok());
    }

    #[test]
    fn single_pd_no_channels() {
        assert!(wf2("ProtectionDomain A(10);").is_ok());
    }

    #[test]
    fn isolated_pd_with_channels_elsewhere() {
        // D has no channels; the rest form a linear chain.
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             ProtectionDomain C(30); ProtectionDomain D(40);
             Chan ab = A --> B; Chan bc = B --> C;")
        .is_ok());
    }

    #[test]
    fn no_channels() {
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);").is_ok());
    }

    #[test]
    fn fan_out_acyclic() {
        // A --> B and A --> C: no cycle.
        assert!(wf2(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan ac = A --> C;",
        )
        .is_ok());
    }

    #[test]
    fn sync_uni_acyclic() {
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Sync Chan ab = A --> B;")
        .is_ok());
    }

    // --- Failing cases ---

    #[test]
    fn bidir_channel_is_two_cycle() {
        // A <-> B produces edges A→B and B→A — a 2-cycle.
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A <-> B;")
        .is_err());
    }

    #[test]
    fn two_async_uni_back_to_back_cycle() {
        // A --> B and B --> A: 2-cycle via two unidirectional channels.
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A --> B; Chan ba = B --> A;")
        .is_err());
    }

    #[test]
    fn three_pd_cycle() {
        // A --> B --> C --> A.
        assert!(wf2(
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C; Chan ca = C --> A;",
        )
        .is_err());
    }

    #[test]
    fn mixed_sync_async_cycle() {
        // One async A --> B and one sync B --> A: 2-cycle mixing channel kinds.
        // Mirrors the worked example in the Lean mechanisation (WellTyped.lean §Wf2 doc).
        // A outranks B so the sync channel runs low-to-high and `resolve` accepts it.
        assert!(wf2("ProtectionDomain A(30); ProtectionDomain B(20);
             Chan async_ab = A --> B;
             Sync Chan sync_ba = B --> A;")
        .is_err());
    }

    #[test]
    fn multiple_channels_same_pair_still_one_edge() {
        // Two channels in the same direction between A and B are a single dependency edge.
        // A --> B twice: B still depends on A once; no cycle.
        assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan c1 = A --> B; Chan c2 = A --> B;")
        .is_ok());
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
