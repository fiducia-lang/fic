//! A graph and its labels: the object `fidus`'s `Ccfg.lean`
//! formalises,
//!
//! ```text
//! Edge (ℓ, g, λ, ℓ')   src, guard, at most one label, target
//! Ccfg (ℓ₀, X, E)      init, exits, edges
//! ```
//!
//! Locations are anonymous numbers. A guard is an edge's field beside its
//! label; the label is what the transition system observes: one of
//! `tast`'s events (a function's run, a send, a receive into its binder,
//! an IRQ) or `Div`'s hang. Guard and label are `tast`'s nodes, their
//! variables the proc vars of the process the edge was written in. An
//! event-less edge is a guarded edge to an exit. A graph is one
//! invocation of its entry point; re-invocation is the scheduler's.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Not;

use serde::Serialize;

use crate::ast::IrqKind;
use crate::base::ProcId;
use crate::tast::{Comm, Event, Expr};

/// A control location: a number, with no store valuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Location(pub usize);

/// What an edge fires.
#[derive(Debug, Clone, Serialize)]
pub enum Label {
    /// A computation, channel or IRQ event.
    Event(Event),
    /// `Div`'s divergence.
    Hang,
}

impl Label {
    /// Whether firing this label parks the invocation until an event is
    /// delivered: a receive, or an IRQ await.
    #[must_use]
    pub fn blocks(&self) -> bool {
        matches!(
            self,
            Label::Event(
                Event::Comm(Comm::Recv { .. })
                    | Event::Irq {
                        kind: IrqKind::Await,
                        ..
                    }
            )
        )
    }
}

/// An edge `(ℓ, g, λ, ℓ')`.
#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    /// Source location.
    pub src: Location,
    /// The process the guard and label were written in: their body vars are
    /// its.
    pub process: ProcId,
    /// Pending guard. `None` is "no guard", distinct from `[⊤]`.
    pub guard: Option<Expr>,
    /// The label fired. `None` is an event-less edge to an exit.
    pub label: Option<Label>,
    /// Target location.
    pub target: Location,
    /// A receive that cannot wait: its guard saw the ring ready
    /// (`ready.rs`). No part of `fidus`'s edge, whose guards read no ring.
    #[serde(skip_serializing_if = "Not::not")]
    pub take: bool,
}

impl Edge {
    /// Whether the edge parks the invocation: its label does, and it is no
    /// take.
    #[must_use]
    pub fn blocks(&self) -> bool {
        !self.take && self.label.as_ref().is_some_and(Label::blocks)
    }
}

/// One entry point's graph `(ℓ₀, X, E)`: one invocation.
#[derive(Debug, Clone, Serialize)]
pub struct Ccfg {
    /// Where the invocation starts.
    pub init: Location,
    /// Where the invocation ends.
    pub exits: BTreeSet<Location>,
    /// Every edge, in flattening order.
    pub edges: Vec<Edge>,
    /// Which process or step a location came from. An annotation for
    /// printing and diagnostics, read by nothing semantic.
    pub names: BTreeMap<Location, String>,
}

impl Ccfg {
    /// The edges out of `l`, in flattening order.
    pub fn out_edges(&self, l: Location) -> impl Iterator<Item = &Edge> {
        self.edges.iter().filter(move |e| e.src == l)
    }
}
