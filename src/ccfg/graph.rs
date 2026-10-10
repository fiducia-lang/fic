//! The communicating control-flow graph (Ccfg) of one entry point — the
//! object `Lean4CoreFi`'s `Ccfg.lean` formalises:
//!
//! ```text
//! Edge  (ℓ, g, e, ℓ')   src, guard, at most one event, target
//! Ccfg  (ℓ₀, X, E)       init, exits, edges
//! ```
//!
//! Locations are anonymous numbers. An edge carries at most one event —
//! [`Event`] already unifies computation and channel events — and an
//! event-less edge is a guarded edge to an exit, reduced silently into the
//! next event. A graph is one invocation of its entry point: reaching an
//! exit ends it, and re-invocation is the scheduler's, not an edge. The
//! `Process → Ccfg` lowering is `flatten.rs`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::ast::{Event, Expr};

/// A control location: a number, with no store valuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct LocationId(pub usize);

/// An edge `(ℓ, g, e, ℓ')`.
#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    /// Source location.
    pub src: LocationId,
    /// Pending guard. `None` is "no guard", distinct from `[⊤]`.
    pub guard: Option<Expr>,
    /// The event fired: [`Event::CPEvent`] is a computation,
    /// [`Event::CMEvent`] and [`Event::IEVENT`] are communication. `None` is
    /// an event-less edge to an exit.
    pub evt: Option<Event>,
    /// Target location.
    pub target: LocationId,
}

/// The label an edge fires with (Λ^p): its event, plain or under a guard —
/// `ev ℓ | gev g ℓ`. Lean's `PrimEvent` carries the evaluated value of a
/// send or receive; statically the label carries the [`Event`] itself, and
/// the value is the interpreter's.
#[derive(Debug, Clone, Serialize)]
pub enum LocalLabel<'a> {
    /// An unguarded edge's label.
    Ev(&'a Event),
    /// A guarded edge's label `[g]ℓ`.
    Gev(&'a Expr, &'a Event),
}

impl LocalLabel<'_> {
    /// The underlying event.
    pub fn base(&self) -> &Event {
        match self {
            LocalLabel::Ev(e) | LocalLabel::Gev(_, e) => e,
        }
    }
}

impl Edge {
    /// The edge's label: `ev` when unguarded, `gev` when guarded; `None`
    /// for an event-less edge, which has no label of its own.
    pub fn label(&self) -> Option<LocalLabel<'_>> {
        let evt = self.evt.as_ref()?;
        Some(match &self.guard {
            None => LocalLabel::Ev(evt),
            Some(g) => LocalLabel::Gev(g, evt),
        })
    }
}

/// A communicating control-flow graph `(ℓ₀, X, E)`: one entry point, one
/// invocation.
#[derive(Debug, Clone, Serialize)]
pub struct Ccfg {
    /// Where the invocation starts.
    pub init: LocationId,
    /// Where the invocation ends.
    pub exits: BTreeSet<LocationId>,
    /// Every edge, in lowering order.
    pub edges: Vec<Edge>,
    /// Which process or step a location came from. An annotation for
    /// printing and diagnostics, read by nothing semantic.
    pub names: BTreeMap<LocationId, String>,
}

impl Ccfg {
    /// A graph with only its initial location.
    pub fn new(init: LocationId) -> Self {
        Self {
            init,
            exits: BTreeSet::new(),
            edges: Vec::new(),
            names: BTreeMap::new(),
        }
    }
}

/// One protection domain's entry-point graphs.
#[derive(Debug, Clone, Serialize)]
pub struct Orchestration {
    /// The protection domain.
    pub pd_name: String,
    /// `microkit.init`.
    pub init: Ccfg,
    /// `microkit.notified`.
    pub notified: Ccfg,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{CommKind, ExprKind, IrqKind, Lit};

    fn lit_true() -> Expr {
        Expr {
            kind: ExprKind::Lit(Lit::Bool(true)),
            span: 0..0,
        }
    }

    #[test]
    fn event_less_edge_is_a_guarded_edge_to_an_exit() {
        let mut g = Ccfg::new(LocationId(0));
        g.exits.insert(LocationId(1));
        g.edges.push(Edge {
            src: LocationId(0),
            guard: Some(lit_true()),
            evt: None,
            target: LocationId(1),
        });
        let e = &g.edges[0];
        assert!(e.guard.is_some());
        assert!(e.evt.is_none());
        assert!(g.exits.contains(&e.target));
    }

    #[test]
    fn edge_with_a_channel_event() {
        let e = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CMEvent {
                channel: "ball".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            target: LocationId(1),
        };
        assert!(matches!(e.evt, Some(Event::CMEvent { .. })));
    }

    #[test]
    fn edge_with_a_computation_event() {
        let e = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CPEvent {
                name: "tally".to_string(),
                carriers: vec![],
                span: 0..0,
            }),
            target: LocationId(1),
        };
        assert!(matches!(e.evt, Some(Event::CPEvent { .. })));
    }

    #[test]
    fn edge_with_an_irq_event_and_a_guard() {
        let e = Edge {
            src: LocationId(0),
            guard: Some(lit_true()),
            evt: Some(Event::IEVENT {
                irq: 159,
                kind: IrqKind::Await,
            }),
            target: LocationId(1),
        };
        assert!(e.guard.is_some());
        assert!(matches!(e.evt, Some(Event::IEVENT { .. })));
    }

    #[test]
    fn labels_follow_the_guard_and_the_event() {
        let evt = Event::CPEvent {
            name: "tally".to_string(),
            carriers: vec![],
            span: 0..0,
        };
        let plain = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(evt.clone()),
            target: LocationId(1),
        };
        assert!(matches!(plain.label(), Some(LocalLabel::Ev(_))));

        let guarded = Edge {
            guard: Some(lit_true()),
            ..plain.clone()
        };
        let label = guarded.label().expect("guarded edge has a label");
        assert!(matches!(label, LocalLabel::Gev(..)));
        assert!(matches!(label.base(), Event::CPEvent { name, .. } if name == "tally"));

        let silent = Edge { evt: None, ..plain };
        assert!(silent.label().is_none());
    }

    #[test]
    fn graph_has_an_init_exits_and_names() {
        let mut g = Ccfg::new(LocationId(0));
        g.names.insert(LocationId(0), "Notified".to_string());
        g.names.insert(LocationId(1), "L1".to_string());
        g.exits.insert(LocationId(1));
        g.edges.push(Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CMEvent {
                channel: "ball".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            target: LocationId(1),
        });

        assert_eq!(g.init, LocationId(0));
        assert_eq!(g.exits.len(), 1);
        assert_eq!(g.edges.len(), 1);
        assert_eq!(g.names[&LocationId(0)], "Notified");
    }

    #[test]
    fn orchestration_wraps_init_and_notified() {
        let orch = Orchestration {
            pd_name: "dd".to_string(),
            init: Ccfg::new(LocationId(0)),
            notified: Ccfg::new(LocationId(0)),
        };
        assert_eq!(orch.pd_name, "dd");
        assert!(orch.init.edges.is_empty());
        assert!(orch.notified.exits.is_empty());
    }
}
