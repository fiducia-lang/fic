//! A `Sync` channel's protected procedure call in the model: two
//! handshakes, the call and the return. The caller's `c!` enters the
//! callee's `protected` graph; the caller then waits until that graph's head
//! answers on the callee's `ret_<pd>`, a signal (the reply carries no value),
//! and the callee goes back to where it was. A callee that binds no
//! `protected` answers at once, as libmicrokit's default does.
//!
//! The callee takes a call only between its `notified` invocations, at a
//! **resume point**: the head, or a location that can park (a blocking
//! out-edge), where the C code returns to the kernel. `prot_from` records
//! which one, so `protected`'s head can go back to it.
//!
//! A `Sync Chan<T>`'s value goes in the global `<c>_val`: UPPAAL runs the
//! sender's update first, so the callee reads the value just sent.
//!
//! Lean's `G-Sync` is a rendezvous of the two ends' terms, with no
//! `protected` entry point; the model follows the C backend instead.

use std::collections::BTreeSet;

use crate::ast::ChannelKind;
use crate::base::PdId;
use crate::ccfg::graph::{Ccfg, Edge, Label, Location};
use crate::tast::{Comm, Event, ProgramView, Ty, TyEnv};

use super::contract::Contracts;
use super::types::uppaal_type;
use super::xta::{GlobalDecl, Transition, Type, TypeExpr, VarDecl};

/// The callee's local: the resume point a call came from.
pub(super) const FROM: &str = "prot_from";

/// The global holding a typed `Sync` channel `c`'s value.
pub(super) fn value(c: &str) -> String {
    format!("{c}_val")
}

/// The channel PD `pd`'s answers go on: the return of a call to it.
pub(super) fn ret(tenv: &TyEnv, pd: PdId) -> String {
    format!("ret_{}", tenv.pds[pd].name)
}

/// The PDs a `Sync` channel calls, once each.
fn callees(tenv: &TyEnv) -> BTreeSet<PdId> {
    tenv.chans
        .iter()
        .filter(|ch| ch.kind == ChannelKind::SyncUni)
        .map(|ch| ch.receiver.pd)
        .collect()
}

/// `chan ret_<pd>;` for each PD a `Sync` channel calls.
pub(super) fn return_decls(tenv: &TyEnv) -> Vec<GlobalDecl> {
    callees(tenv)
        .into_iter()
        .map(|pd| {
            GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(Type::Chan),
                ret(tenv, pd),
                None,
            ))
        })
        .collect()
}

/// Where `notified` waits for the kernel: its head and every location that
/// can park, in id order.
pub(super) fn resume_points(notified: &Ccfg) -> Vec<Location> {
    let mut points = BTreeSet::from([notified.init]);
    points.extend(notified.edges.iter().filter(|e| e.blocks()).map(|e| e.src));
    points.into_iter().collect()
}

/// A call: `c!` with the value into `<c>_val`, then the wait for the
/// callee's return.
pub(super) struct Call {
    /// The channel's name.
    pub chan: String,
    /// The value's assignment, for a `Sync Chan<T>`.
    pub update: Option<String>,
    /// The callee's return channel.
    pub ret: String,
}

/// `edge`'s call, if it sends on a `Sync` channel.
pub(super) fn send(names: ProgramView<'_>, contracts: &Contracts<'_>, edge: &Edge) -> Option<Call> {
    let Some(Label::Event(Event::Comm(Comm::Send { chan, expr, .. }))) = &edge.label else {
        return None;
    };
    let ch = names.chan(*chan);
    if ch.kind != ChannelKind::SyncUni {
        return None;
    }
    let typed = ch
        .payload
        .as_ref()
        .is_some_and(|t| !matches!(t, Ty::Array { .. }));
    let update = expr.as_ref().filter(|_| typed).map(|e| {
        let v = contracts.value(names, edge.process, e);
        format!("{} = {v}", value(&ch.name))
    });
    Some(Call {
        chan: ch.name.clone(),
        update,
        ret: ret(names.tenv, ch.receiver.pd),
    })
}

/// `<c>_val` for each typed `Sync` channel; an array value has no model type.
pub(super) fn value_decls(tenv: &TyEnv) -> Vec<GlobalDecl> {
    tenv.chans
        .iter()
        .filter(|ch| ch.kind == ChannelKind::SyncUni)
        .filter_map(|ch| {
            let ty = ch
                .payload
                .as_ref()
                .filter(|t| !matches!(t, Ty::Array { .. }))?;
            Some(GlobalDecl::Var(VarDecl::single(
                TypeExpr::plain(uppaal_type(tenv, ty)),
                value(&ch.name),
                None,
            )))
        })
        .collect()
}

/// The calls: from each resume point, one edge per arm of `protected`'s
/// head, `c?` into that arm's target, taking the value into its binder.
/// `at` gives a location's id, `points` the resume points' ids.
pub(super) fn calls(
    names: ProgramView<'_>,
    protected: &Ccfg,
    points: &[String],
    at: impl Fn(Location) -> String,
) -> Vec<Transition> {
    let mut out = Vec::new();
    for edge in protected.out_edges(protected.init) {
        let Some(Label::Event(Event::Comm(Comm::Recv { chan, binder, .. }))) = &edge.label else {
            unreachable!("wfcheck: the protected head is Sync receives");
        };
        let ch = names.chan(*chan);
        let take = binder
            .filter(|_| {
                ch.payload
                    .as_ref()
                    .is_some_and(|t| !matches!(t, Ty::Array { .. }))
            })
            .map(|b| {
                let var = &names.body().processes[edge.process].body_vars[b].name;
                format!("{var} = {}", value(&ch.name))
            });
        for (k, point) in points.iter().enumerate() {
            let from = format!("{FROM} = {k}");
            out.push(Transition {
                source: point.clone(),
                target: at(edge.target),
                select: None,
                guard: None,
                sync: Some(format!("{}?", ch.name)),
                update: Some(
                    take.as_ref()
                        .map_or(from.clone(), |t| format!("{t}, {from}")),
                ),
            });
        }
    }
    out
}

/// The returns: from `protected`'s head `head`, answering on `ret`, back
/// to the resume point the call came from.
pub(super) fn returns(head: &str, ret: &str, points: &[String]) -> Vec<Transition> {
    points
        .iter()
        .enumerate()
        .map(|(k, point)| Transition {
            source: head.to_owned(),
            target: point.clone(),
            select: None,
            guard: Some(format!("{FROM} == {k}")),
            sync: Some(format!("{ret}!")),
            update: None,
        })
        .collect()
}

/// A callee that binds no `protected`: libmicrokit's default answers each
/// call at once. From each resume point, `c?` to `answer`, whose own
/// location returns there on `ret`: `(answer location, the transitions)`
/// per resume point.
pub(super) fn defaults(
    names: ProgramView<'_>,
    ret: &str,
    points: &[String],
) -> Vec<(String, Vec<Transition>)> {
    let chans: Vec<&str> = names
        .tenv
        .chans
        .iter()
        .filter(|ch| ch.kind == ChannelKind::SyncUni && ch.receiver.pd == names.pd)
        .map(|ch| ch.name.as_str())
        .collect();
    if chans.is_empty() {
        return Vec::new();
    }
    points
        .iter()
        .map(|point| {
            let answer = format!("{point}_answer");
            let mut out: Vec<Transition> = chans
                .iter()
                .map(|c| Transition {
                    source: point.clone(),
                    target: answer.clone(),
                    select: None,
                    guard: None,
                    sync: Some(format!("{c}?")),
                    update: None,
                })
                .collect();
            out.push(Transition {
                source: answer.clone(),
                target: point.clone(),
                select: None,
                guard: None,
                sync: Some(format!("{ret}!")),
                update: None,
            });
            (answer, out)
        })
        .collect()
}
