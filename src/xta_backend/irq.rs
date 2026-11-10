//! An awaited IRQ in the model. The device behind it is the `Environment`
//! template, which raises it whenever it is not already raised, for ever, as
//! a harness keeps feeding a NIC; a raise while one is pending coalesces, as
//! a notification does. The PD's `irq?N` takes the pending raise. So the
//! device always has a move unless a raise waits that no PD takes: a
//! deadlock is a stuck system, never one at rest.

use std::collections::BTreeSet;

use crate::ast::IrqKind;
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

/// The IRQs any program awaits.
pub(super) fn awaited(system: &System) -> BTreeSet<u32> {
    system
        .programs
        .iter()
        .flat_map(|o| o.init.edges.iter().chain(&o.notified.edges))
        .filter_map(|e| match &e.label {
            Some(Label::Event(Event::Irq {
                irq,
                kind: IrqKind::Await,
            })) => Some(*irq),
            _ => None,
        })
        .collect()
}

/// Each awaited IRQ's pending flag.
pub(super) fn decls(irqs: &BTreeSet<u32>) -> Vec<GlobalDecl> {
    irqs.iter()
        .map(|n| GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Bool), pend(*n), None)))
        .collect()
}

/// The `Environment` template, one location raising each IRQ in `irqs`
/// whenever it is not raised; `None` without an awaited IRQ.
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
            guard: Some(format!("!{}", pend(*n))),
            sync: None,
            update: Some(format!("{} = true", pend(*n))),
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
