//! The guard rule, the Lean's Wf3 (`choicesWf`, `Proc.choicesLead`), on the
//! typed term of each entry point's body.
//!
//! A choice tree is a `[]` or a guard with the guards and choices nested
//! directly in it (`branchesOf`): its leaves are what is left, each under
//! the conjunction of the guards above it in the tree. Outside the head:
//!
//! - every leaf of a choice is guarded (`choicesLead`, and with it `[⊤]`
//!   overlapping every other branch): a branch with no guard;
//! - no two leaves' conjunctions hold together, unless both receive, on
//!   different channels (`branchesApart`);
//! - one of them always holds (`branchesExhaustive`); a lone guard is a tree
//!   of one leaf, so it can block.
//!
//! Each choice is checked on its own guards: a choice after a `;`, a prefix
//! or a call is a tree of its own, whatever guards enclose it. The graph
//! does not tell them apart, since flattening conjoins an enclosing guard
//! onto the first edges of the choice it guards.
//!
//! The term is where this check runs for now; the aim is to run it on the
//! Ccfg, as the other graph checks are, once an edge records which choice
//! each conjunct of its guard comes from (#691).
//!
//! The walk unfolds a process at its first reference and stops at one being
//! walked, as flattening does (`μ` and `X`). The head, where the entry
//! starts, is `recv_head.rs`'s and `protected.rs`'s: its trees are not
//! checked here, but a branch there that is a call does not begin with an
//! event (`choicesLead`). A `default` is already a guard (`rast/desugar.rs`).

use std::ops::Range;

use crate::base::ProcId;
use crate::ccfg::{is_skip, pend_guard};
use crate::tast::{Event, Expr, Proc};

use super::recv_head::Receive;
use super::wellformed::{satisfiable, when, Graph, Verdict};

/// A leaf of a choice tree: the guards above it in the tree, and the term.
struct Leaf<'a> {
    guards: Vec<&'a Expr>,
    term: &'a Proc,
}

impl Leaf<'_> {
    /// Its guards' conjunction, enclosing guard on the left.
    fn conjunction(&self) -> Option<Expr> {
        self.guards
            .iter()
            .fold(None, |acc, g| Some(pend_guard(acc, g)))
    }

    /// What it receives from, when it begins with a receive.
    fn receive(&self) -> Option<Receive> {
        match self.term {
            Proc::Prefix(event, _) => Receive::of_event(event),
            _ => None,
        }
    }
}

impl<'a> Graph<'a> {
    /// The guard rule on the body of `entry`, outside its head.
    pub(super) fn choices(&mut self, entry: ProcId) {
        let body = &self.view.body().processes[entry].body;
        self.term(body, entry, true, &mut vec![entry]);
    }

    /// Every choice tree of `term`, written in `process`; `head` while the
    /// entry has taken no step; `walking` the processes unfolded.
    fn term(&mut self, term: &'a Proc, process: ProcId, head: bool, walking: &mut Vec<ProcId>) {
        match term {
            Proc::Skip | Proc::Div | Proc::Decl(_) => {}
            Proc::Prefix(_, rest) => self.term(rest, process, false, walking),
            Proc::Seq(parts) => {
                let mut head = head;
                for part in parts {
                    self.term(part, process, head, walking);
                    head &= is_skip(part);
                }
            }
            Proc::Ref {
                process: called, ..
            } => {
                if !walking.contains(called) {
                    walking.push(*called);
                    let body = &self.view.body().processes[*called].body;
                    self.term(body, *called, head, walking);
                    walking.pop();
                }
            }
            Proc::Guard(..) | Proc::Choice(_) => {
                let mut leaves = Vec::new();
                collect(term, &mut Vec::new(), &mut leaves);
                if head {
                    self.calls_at_head(&leaves, process);
                } else {
                    self.tree(&leaves, process);
                }
                for leaf in &leaves {
                    self.term(leaf.term, process, head, walking);
                }
            }
        }
    }

    /// The guard rule on one tree's leaves, outside the head.
    fn tree(&mut self, leaves: &[Leaf<'a>], process: ProcId) {
        let mut found = Vec::new();
        if leaves.len() > 1 {
            for leaf in leaves.iter().filter(|l| l.guards.is_empty()) {
                found.push((
                    self.leaf_span(leaf, process),
                    "a branch with no guard: outside the head a choice is decided by its guards — \
                     guard it, or make it the `default`"
                        .to_owned(),
                ));
            }
        }
        let render = |e: &Expr, p: ProcId, ids: bool| self.render(e, p, ids);
        let guarded: Vec<(&Leaf, Expr)> = leaves
            .iter()
            .filter_map(|l| l.conjunction().map(|g| (l, g)))
            .collect();
        for (i, (a, ga)) in guarded.iter().enumerate() {
            for (b, gb) in &guarded[i + 1..] {
                if let (Some(ra), Some(rb)) = (a.receive(), b.receive()) {
                    if ra != rb {
                        continue;
                    }
                }
                let what = match satisfiable(
                    &[(ga, process, true), (gb, process, true)],
                    self.view.tenv,
                    &render,
                ) {
                    Verdict::Unsat => continue,
                    Verdict::Sat(w) => format!("can both be enabled {}", when(&w)),
                    Verdict::Unknown => {
                        "could not be shown exclusive: too many conditions".to_owned()
                    }
                };
                found.push((gb.span.clone(), format!("two branches {what}")));
            }
        }
        // A leaf with no guard is always enabled: reported above, and exhaustive.
        if guarded.len() == leaves.len() {
            let conds: Vec<(&Expr, ProcId, bool)> =
                guarded.iter().map(|(_, g)| (g, process, false)).collect();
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
            if let (Some(what), Some((_, first))) = (what, guarded.first()) {
                found.push((first.span.clone(), format!("a choice: {what}")));
            }
        }
        for (span, message) in found {
            self.report(process, span, &message);
        }
    }

    /// At the head every branch receives; one that is a call merges the
    /// called process's receives into the head, but a branch of a choice
    /// begins with an event or a guard (`choicesLead`).
    fn calls_at_head(&mut self, leaves: &[Leaf<'a>], process: ProcId) {
        if leaves.len() < 2 {
            return;
        }
        for leaf in leaves {
            if let Proc::Ref { span, .. } = leaf.term {
                if leaf.guards.is_empty() {
                    self.report(
                        process,
                        span.clone(),
                        "a branch of the head that is a call: a branch of a choice begins with \
                         an event or a guard — write the call's receives here",
                    );
                }
            }
        }
    }

    /// Where a leaf is: its guard, else its first event, else the call.
    fn leaf_span(&self, leaf: &Leaf, process: ProcId) -> Range<usize> {
        if let Some(g) = leaf.conjunction() {
            return g.span;
        }
        match leaf.term {
            Proc::Prefix(event, _) => self.term_event_span(event, process),
            Proc::Ref { span, .. } => span.clone(),
            _ => self.view.body().processes[process].sig.span.clone(),
        }
    }

    /// An event's span, else its process's.
    fn term_event_span(&self, event: &Event, process: ProcId) -> Range<usize> {
        use crate::tast::Comm;
        match event {
            Event::Comp { span, .. }
            | Event::Comm(Comm::Send { span, .. } | Comm::Recv { span, .. }) => span.clone(),
            Event::Irq { .. } => self.view.body().processes[process].sig.span.clone(),
        }
    }
}

/// The leaves of the tree at `term` (`branchesOf`), each under `guards`.
fn collect<'a>(term: &'a Proc, guards: &mut Vec<&'a Expr>, leaves: &mut Vec<Leaf<'a>>) {
    match term {
        Proc::Guard(g, inner) => {
            guards.push(g);
            collect(inner, guards, leaves);
            guards.pop();
        }
        Proc::Choice(sides) => {
            for side in sides {
                collect(side, guards, leaves);
            }
        }
        _ => leaves.push(Leaf {
            guards: guards.clone(),
            term,
        }),
    }
}
