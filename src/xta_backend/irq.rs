//! An IRQ in the model, as seL4 handles one. The device behind it is the
//! `Environment` template, which raises it for ever, as a harness keeps
//! feeding a NIC. A raise masks the IRQ until the driver acks it (`irq!N`),
//! as the kernel does, so the device raises again only after the ack; the
//! PD's `irq?N` takes the raise. So the device always has a move unless a
//! driver never takes or never acks its IRQ: a deadlock is a stuck driver,
//! never a system at rest.

use std::collections::BTreeSet;

use crate::ccfg::graph::Label;
use crate::ccfg::system::System;
use crate::tast::Event;

use super::xta::{
    GlobalDecl, Location, LocationKind, Template, Transition, Type, TypeExpr, VarDecl,
};

/// IRQ `n` is raised and not yet taken.
fn pend(n: u32) -> String {
    format!("irq_{n}_pend")
}

/// IRQ `n` is raised and not yet acked: the kernel masks it.
fn masked(n: u32) -> String {
    format!("irq_{n}_masked")
}

/// The IRQs any program awaits or acks.
pub(super) fn awaited(system: &System) -> BTreeSet<u32> {
    system
        .programs
        .iter()
        .flat_map(|o| o.init.edges.iter().chain(&o.notified.edges))
        .filter_map(|e| match &e.label {
            Some(Label::Event(Event::Irq { irq, .. })) => Some(*irq),
            _ => None,
        })
        .collect()
}

/// Each IRQ's pending and masked flags.
pub(super) fn decls(irqs: &BTreeSet<u32>) -> Vec<GlobalDecl> {
    irqs.iter()
        .flat_map(|n| [pend(*n), masked(*n)])
        .map(|flag| GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Bool), flag, None)))
        .collect()
}

/// The `Environment` template, one location raising each IRQ in `irqs`
/// whenever it is not masked, which masks it; `None` without an IRQ.
pub(super) fn environment(irqs: &BTreeSet<u32>) -> Option<Template> {
    if irqs.is_empty() {
        return None;
    }
    let id = "Environment_Idle".to_owned();
    let transitions = irqs
        .iter()
        .map(|n| Transition {
            source: id.clone(),
            target: id.clone(),
            select: None,
            guard: Some(format!("!{}", masked(*n))),
            sync: None,
            update: Some(format!("{} = true, {} = true", pend(*n), masked(*n))),
        })
        .collect();
    Some(Template {
        name: "Environment".to_owned(),
        params: Vec::new(),
        declarations: Vec::new(),
        locations: vec![Location {
            id: id.clone(),
            name: "Idle".to_owned(),
            invariant: None,
            kind: LocationKind::Normal,
        }],
        init: id,
        transitions,
    })
}

/// `irq?n`: taken while raised, clearing it.
pub(super) fn take(n: u32, guard: Option<String>) -> (String, String) {
    let g = match guard {
        Some(g) => format!("({g}) && {}", pend(n)),
        None => pend(n),
    };
    (g, format!("{} = false", pend(n)))
}

/// `irq!n`: the driver acks it, and the kernel unmasks it.
pub(super) fn ack(n: u32) -> String {
    format!("{} = false", masked(n))
}
