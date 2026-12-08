//! One Ccfg edge as UPPAAL transitions: its guard printed as is, its event
//! as `(synchronisation, update)`, a buffered channel's send and receive on
//! its queue, a computation event as a call of its function with its
//! carriers. A silent edge is unlabelled, and `hang` an unlabelled self-loop.

use crate::ast::{ChannelKind, IrqKind};
use crate::base::{ProcId, VarRef};
use crate::ccfg::graph::{Edge, Label};
use crate::tast::{Comm, Event, ProgramView};

use super::automaton::{location_id, Graph};
use super::channel::toward;
use super::func::Func;
use super::xta::Transition;
use super::{irq, queue};

/// A kick changes nothing the model has: the device is not in it.
fn is_kick(label: &Label) -> bool {
    matches!(
        label,
        Label::Event(Event::Irq {
            kind: IrqKind::Kick,
            ..
        })
    )
}

/// One Ccfg edge as its transitions: guard via [`Func::guard`]; `hang`
/// and silent edges unlabelled. A buffered send is two, Send and Loss
/// ([`queue::send`]). In a PD that receives on a buffered channel, any other
/// receive or IRQ is a notification, so it wakes the PD.
pub(super) fn transpile_edge(
    pd: &str,
    graph: Graph,
    edge: &Edge,
    (names, func, buffered): (ProgramView<'_>, &Func<'_>, &queue::Buffered),
) -> Vec<Transition> {
    let guard = edge
        .guard
        .as_ref()
        .map(|g| func.guard(names, edge.process, g));
    let at = |guard, sync, update| Transition {
        source: location_id(pd, graph, edge.src),
        target: location_id(pd, graph, edge.target),
        select: None,
        guard,
        sync,
        update,
    };
    if let Some(Label::Event(Event::Comm(comm))) = &edge.label {
        let (Comm::Send { chan, .. } | Comm::Recv { chan, .. }) = comm;
        let ch = names.chan(*chan);
        if ch.buffer.is_some() {
            return match comm {
                Comm::Send { expr, .. } => queue::send(
                    &ch.name,
                    guard,
                    expr.as_ref().map(|e| func.value(names, edge.process, e)),
                )
                .into_iter()
                .map(|(g, u)| at(Some(g), None, u))
                .collect(),
                Comm::Recv { binder, .. } => {
                    let binder = binder.map(|b| {
                        names.body().processes[edge.process].body_vars[b]
                            .name
                            .as_str()
                    });
                    let n = buffered.capacity.get(chan).copied().unwrap_or(0);
                    let (g, u) = queue::recv(&ch.name, guard, binder, n);
                    vec![at(Some(g), None, Some(u))]
                }
            };
        }
    }
    // A computation event whose ranged calls the edge chooses (`Choice`).
    if let Some(Label::Event(Event::Comp {
        event, carriers, ..
    })) = &edge.label
    {
        let choices = func.choices(names, *event);
        if !choices.is_empty() {
            let select = choices
                .iter()
                .map(|c| format!("{} : int[{}, {}]", c.name, c.range.0, c.range.1))
                .collect::<Vec<_>>()
                .join(", ");
            let ensures = choices
                .iter()
                .flat_map(|c| c.guard.iter().map(|g| format!("({g})")))
                .collect::<Vec<_>>()
                .join(" && ");
            let guard = Some(match guard {
                Some(g) => format!("({g}) && {ensures}"),
                None => ensures,
            });
            let args: Vec<&str> = carrier_args(names, edge.process, carriers)
                .into_iter()
                .chain(choices.iter().map(|c| c.name.as_str()))
                .collect();
            let call = format!(
                "{}({})",
                names.body().events[*event].sig.name,
                args.join(", ")
            );
            let mut t = at(guard, None, Some(call));
            t.select = Some(select);
            return vec![t];
        }
    }
    let (guard, sync, mut update) = match &edge.label {
        Some(Label::Event(Event::Irq {
            irq,
            kind: IrqKind::Await,
        })) => {
            let (g, u) = irq::take(*irq, guard);
            (Some(g), None, Some(u))
        }
        Some(Label::Event(Event::Irq {
            irq,
            kind: IrqKind::Ack,
        })) => (guard, None, Some(irq::ack(*irq))),
        Some(label) if is_kick(label) => (guard, None, None),
        None | Some(Label::Hang) => (guard, None, None),
        Some(Label::Event(event)) => {
            let (sync, update) = transpile_event(names, edge.process, event);
            (guard, sync, update)
        }
    };
    if edge.blocks() && !buffered.received.is_empty() {
        let wake = format!("{} = true", queue::AWAKE);
        update = Some(update.map_or(wake.clone(), |u| format!("{u}, {wake}")));
    }
    vec![at(guard, sync, update)]
}

pub(super) fn silent(source: String, target: String) -> Transition {
    Transition {
        source,
        target,
        ..Transition::default()
    }
}

/// Transpile one event use-site to its UPPAAL transition labels:
/// `(synchronisation, update)`.
fn transpile_event(
    names: ProgramView<'_>,
    process: ProcId,
    event: &Event,
) -> (Option<String>, Option<String>) {
    match event {
        Event::Comm(comm @ (Comm::Send { chan, .. } | Comm::Recv { chan, .. })) => {
            let ch = names.chan(*chan);
            let send = matches!(comm, Comm::Send { .. });
            // A send goes on the half toward the other end, a receive on the
            // half toward this one.
            let other = if ch.sender.pd == names.pd {
                ch.receiver.pd
            } else {
                ch.sender.pd
            };
            let sync = match (ch.kind, send) {
                (ChannelKind::SyncUni, true) => format!("{}!", ch.name),
                (ChannelKind::SyncUni, false) => format!("{}?", ch.name),
                (_, true) => format!("{}_send!", toward(names.tenv, ch, other)),
                (_, false) => format!("{}_recv?", toward(names.tenv, ch, names.pd)),
            };
            (Some(sync), None)
        }
        Event::Comp {
            event, carriers, ..
        } => {
            // The event's template-local function, its carriers as its
            // arguments; an update label is an expression, so no `;`.
            let args = carrier_args(names, process, carriers).join(", ");
            (
                None,
                Some(format!("{}({args})", names.body().events[*event].sig.name)),
            )
        }
        Event::Irq { .. } => {
            // IRQ events are not modelled: the edge is unlabelled.
            (None, None)
        }
    }
}

/// The variables an event use passes as its carriers, by name in the
/// using process.
fn carrier_args<'a>(names: ProgramView<'a>, process: ProcId, carriers: &[VarRef]) -> Vec<&'a str> {
    let body_vars = &names.body().processes[process].body_vars;
    carriers
        .iter()
        .map(|v| names.var_in(body_vars, *v))
        .collect()
}
