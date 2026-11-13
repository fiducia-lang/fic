//! Outside the head of `notified` and of `protected`, the guards decide
//! every choice. At each location but `init` with several out-edges, or a
//! guarded one, the edges are all guarded, pairwise disjoint in every state,
//! and exhaustive. A `default` is already a guard (`rast/desugar.rs`); a
//! lone guard can block.
//!
//! Unlike `WellFormed.lean`'s Wf3, every pair is compared, and a branch need
//! not begin with an event (`branchWf`).

use crate::base::ProcId;
use crate::ccfg::graph::Edge;
use crate::tast::Expr;

use super::wellformed::{satisfiable, when, Graph, Verdict};

impl Graph<'_> {
    /// The guard rule at one location, `edges` its out-edges.
    pub(super) fn choice(&mut self, edges: &[&Edge]) {
        let guarded: Vec<(&Edge, &Expr)> = edges
            .iter()
            .filter_map(|e| e.guard.as_ref().map(|g| (*e, g)))
            .collect();
        if edges.len() < 2 && guarded.is_empty() {
            return;
        }
        let mut found = Vec::new();
        for edge in edges.iter().filter(|e| e.guard.is_none()) {
            found.push((
                edge.process,
                self.event_span(edge),
                "a branch with no guard: outside the head a choice is decided by its guards — \
                 guard it, or make it the `default`"
                    .to_owned(),
            ));
        }
        let render = |e: &Expr, process: ProcId, ids: bool| self.render(e, process, ids);
        for (i, (a, ga)) in guarded.iter().enumerate() {
            for (b, gb) in &guarded[i + 1..] {
                let what = match satisfiable(
                    &[(ga, a.process, true), (gb, b.process, true)],
                    self.view.tenv,
                    &render,
                ) {
                    Verdict::Unsat => continue,
                    Verdict::Sat(w) => format!("can both be enabled {}", when(&w)),
                    Verdict::Unknown => {
                        "could not be shown exclusive: too many conditions".to_owned()
                    }
                };
                found.push((b.process, self.span(b), format!("two branches {what}")));
            }
        }
        // An unguarded edge is always enabled: reported above, and exhaustive.
        if guarded.len() == edges.len() {
            let conds: Vec<(&Expr, ProcId, bool)> = guarded
                .iter()
                .map(|(e, g)| (*g, e.process, false))
                .collect();
            let what = match satisfiable(&conds, self.view.tenv, &render) {
                Verdict::Unsat => None,
                Verdict::Sat(w) => Some(format!(
                    "no branch is enabled {}, and the process blocks for ever — add a `default`",
                    when(&w)
                )),
                Verdict::Unknown => {
                    Some("its guards could not be shown exhaustive: too many conditions".to_owned())
                }
            };
            if let (Some(what), Some((first, _))) = (what, guarded.first()) {
                found.push((first.process, self.span(first), format!("a choice: {what}")));
            }
        }
        for (process, span, message) in found {
            self.report(process, span, &message);
        }
    }
}
