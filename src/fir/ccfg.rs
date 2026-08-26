//! CCFG — the Communicating Control-Flow Graph.
//!
//! The flattened control-flow graph for one Microkit entry point (`init`
//! or `notified` today; `protected` once [`crate::platform::microkit`]
//! models it). Locations are bare control points; transitions carry a
//! `guard` (a pure boolean precondition), and up to one of `comm` (a
//! channel/IRQ action) or `comp` (a computation-event effect) — see
//! [`Transition`] for why both reuse [`crate::ast::event::Event`]
//! directly rather than introducing new wrapper types.
//!
//! A [`Ccfg`] is deliberately a flattened CFG, **not** a
//! checkable/verification model: it is a shared syntactic artifact that
//! both the executable-compilation backend and future model-checking
//! backends build their own checkable model on top of. No enablement
//! predicate for `comm` and no channel buffer semantics live here — both
//! are runtime concerns owned by a pluggable channel library outside this
//! crate.
//!
//! One PD's full behaviour, spanning all of its bound entry points, is an
//! [`Orchestration`] — see `ast/process.rs`, which already documents
//! `Process` as "the orchestration layer of a Fiducia protection domain."

use std::collections::HashMap;

use serde::Serialize;

use crate::ast::{Event, Expr};

/// Stable identifier for a [`Location`] — an index into [`Ccfg::locations`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct LocationId(pub usize);

/// A control location: source/destination of a [`Transition`].
///
/// Named "location" (not "state") deliberately — a location is a bare
/// control point, not a full state (location + variable valuation),
/// matching UPPAAL/UTAP's own vocabulary and avoiding collision with the
/// model-checking sense of "state."
#[derive(Debug, Clone, Serialize)]
pub struct Location {
    /// This location's identity.
    pub id: LocationId,
    /// Display name for debugging/printing — e.g. the process name this
    /// location was derived from, or a synthesized step label. Purely
    /// cosmetic, carries no execution semantics; the location is
    /// otherwise deliberately opaque (a resume/PC marker for the
    /// executable backend, and committed/urgent flags, are both
    /// deferred — no decision yet on where that metadata attaches).
    pub name: String,
}

/// A directed edge between two locations.
///
/// Firing requires `guard ∧ comm-enabled` — enablement itself is not
/// modelled here, it is a model-checking-backend concern built on top of
/// this IR, not part of it. Once fired, `comp` applies its effect.
///
/// `comm` and `comp` both reuse [`Event`] as-is rather than introducing
/// new wrapper types: `Event` already draws exactly the line this IR
/// needs — [`Event::CPEvent`] ("**comp**utation event," the
/// register-update side) versus [`Event::CMEvent`] / [`Event::IEVENT`]
/// (channel/IRQ, the **comm**unication side). A single
/// [`crate::ast::process::Process::Prefix`] only ever carries one atomic
/// `Event`, so in practice exactly one of `comm` / `comp` is populated
/// per transition — the two fields exist for the naming clarity of
/// reading a transition's shape, not because both can hold data at once.
#[derive(Debug, Clone, Serialize)]
pub struct Transition {
    /// Source location.
    pub source: LocationId,
    /// Target location.
    pub target: LocationId,
    /// Pure boolean precondition over registers.
    pub guard: Option<Expr>,
    /// Channel/IRQ action. Expected to hold [`Event::CMEvent`] or
    /// [`Event::IEVENT`].
    pub comm: Option<Event>,
    /// Computation-event effect. Expected to hold [`Event::CPEvent`].
    pub comp: Option<Event>,
}

/// The flattened control-and-communication graph for one entry point.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Ccfg {
    /// Every location in this graph.
    pub locations: Vec<Location>,
    /// The entry location. `None` for an empty/not-yet-populated graph.
    pub initial: Option<LocationId>,
    /// Every transition in this graph.
    pub transitions: Vec<Transition>,
    /// Entry location for each named process flattened into this graph
    /// (the bound process, plus any non-bound helper processes reachable
    /// via `ProcessRef` back-edges) — lets a `ProcessRef` transition
    /// target the right location. Mirrors
    /// [`crate::uppaal::lower`]'s `TemplateBuilder::process_heads`.
    pub process_heads: HashMap<String, LocationId>,
}

/// One PD's full behaviour, spanning its bound entry points.
///
/// `protected` will join `init`/`notified` once
/// [`crate::platform::microkit::EntryPoints`] models it.
#[derive(Debug, Clone, Serialize)]
pub struct Orchestration {
    /// The protection domain this orchestration belongs to.
    pub pd_name: String,
    /// The `microkit.init` entry point's graph.
    pub init: Ccfg,
    /// The `microkit.notified` entry point's graph.
    pub notified: Ccfg,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{CommKind, IrqKind};

    fn loc(id: usize, name: &str) -> Location {
        Location {
            id: LocationId(id),
            name: name.to_string(),
        }
    }

    #[test]
    fn transition_with_guard_only() {
        let t = Transition {
            source: LocationId(0),
            target: LocationId(1),
            guard: Some(Expr {
                kind: crate::ast::ExprKind::Lit(crate::ast::Lit::Bool(true)),
                span: 0..0,
            }),
            comm: None,
            comp: None,
        };
        assert!(t.guard.is_some());
        assert!(t.comm.is_none());
        assert!(t.comp.is_none());
    }

    #[test]
    fn transition_with_comm_only() {
        let t = Transition {
            source: LocationId(0),
            target: LocationId(1),
            guard: None,
            comm: Some(Event::CMEvent {
                channel: "irq".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            comp: None,
        };
        assert!(matches!(t.comm, Some(Event::CMEvent { .. })));
    }

    #[test]
    fn transition_with_comp_only() {
        let t = Transition {
            source: LocationId(0),
            target: LocationId(1),
            guard: None,
            comm: None,
            comp: Some(Event::CPEvent {
                name: "handle_irq".to_string(),
                carriers: vec![],
                span: 0..0,
            }),
        };
        assert!(matches!(t.comp, Some(Event::CPEvent { .. })));
    }

    #[test]
    fn transition_with_irq_comm_and_guard() {
        let t = Transition {
            source: LocationId(0),
            target: LocationId(1),
            guard: Some(Expr {
                kind: crate::ast::ExprKind::Lit(crate::ast::Lit::Bool(true)),
                span: 0..0,
            }),
            comm: Some(Event::IEVENT {
                irq: 159,
                kind: IrqKind::Await,
            }),
            comp: None,
        };
        assert!(t.guard.is_some());
        assert!(matches!(t.comm, Some(Event::IEVENT { .. })));
    }

    #[test]
    fn ccfg_construction_and_process_heads() {
        let mut ccfg = Ccfg::default();
        ccfg.locations.push(loc(0, "Notified"));
        ccfg.locations.push(loc(1, "Notified_step_0"));
        ccfg.initial = Some(LocationId(0));
        ccfg.process_heads
            .insert("Notified".to_string(), LocationId(0));
        ccfg.transitions.push(Transition {
            source: LocationId(0),
            target: LocationId(1),
            guard: None,
            comm: Some(Event::CMEvent {
                channel: "irq".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            comp: None,
        });

        assert_eq!(ccfg.locations.len(), 2);
        assert_eq!(ccfg.initial, Some(LocationId(0)));
        assert_eq!(ccfg.process_heads["Notified"], LocationId(0));
    }

    #[test]
    fn orchestration_wraps_init_and_notified() {
        let orch = Orchestration {
            pd_name: "dd".to_string(),
            init: Ccfg::default(),
            notified: Ccfg::default(),
        };
        assert_eq!(orch.pd_name, "dd");
        assert!(orch.init.locations.is_empty());
        assert!(orch.notified.locations.is_empty());
    }
}
