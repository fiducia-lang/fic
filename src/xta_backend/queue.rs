//! A buffered channel in the model, at #601's abstraction: the ring as
//! a `queue`, its length in place of the two indices, the signal word, and
//! Microkit's pending notification; its values beside it, `q_c_val`, slot 0
//! the head, shifted down on a receive (no indices). A send that goes in claims the
//! receiver's request (filib's swap); a receiver parks in one atomic step that
//! asks again where the C's tests of its buffered arms ask ([`asks`]), and
//! wakes on a pending notification. Each ring holds at most [`MODEL_CAPACITY`] in the model,
//! which is sound once #601's obligation 6 (a small N) is proved.
//!
//! A ring a Pancake file works (`by "ring.pnk"`) is not a `queue` but a
//! `ring`, with its words, and its ends make the steps of `steps`. It keeps
//! this module's names (`q_c`, its `length`, `pend_c`, `q_c_val`), so a
//! query reads either kind alike.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::once;

use crate::base::{ChanId, IdVec};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location};
use crate::ccfg::ready::{join, reads};
use crate::ccfg::Ring;
use crate::tast::{self, Comm, Event, ProgramView, Ty, TyEnv};

use super::func::Func;
use super::steps;
use super::types::uppaal_type;
use super::xta::{
    ArrayDim, DeclId, Declarator, Expr, Field, FieldInit, GlobalDecl, Initializer, ProcLocalDecl,
    Transition, Type, TypeDef, TypeExpr, VarDecl,
};

/// A ring's capacity in the model.
pub(super) const MODEL_CAPACITY: u64 = 3;

/// A receiving PD's local: running (draining), not parked.
pub(super) const AWAKE: &str = "awake";

/// The `queue` of channel `c`.
pub(super) fn queue(c: &str) -> String {
    format!("q_{c}")
}

/// The values in channel `c`'s queue, its head first; of a `ring`, its
/// slots.
pub(super) fn values(c: &str) -> String {
    format!("q_{c}_val")
}

/// Microkit's pending notification on channel `c`.
pub(super) fn pend(c: &str) -> String {
    format!("pend_{c}")
}

/// `ready(c)`: the ring holds a value.
pub(super) fn ready(c: &str) -> String {
    format!("{}.length > 0", queue(c))
}

/// The `queue` typedef and each buffered channel's queue and pending bit;
/// for the rings a Pancake file works, the `ring` typedef and its functions
/// (`steps`) and each one's ring; nothing without a buffered channel.
pub(super) fn decls(tenv: &TyEnv, rings: &IdVec<ChanId, Option<Ring>>) -> Vec<GlobalDecl> {
    let buffered: Vec<(&str, u64, Option<&Ty>, bool)> = tenv
        .chans
        .iter_enumerated()
        .filter_map(|(id, ch)| {
            let ring = rings[id].as_ref()?;
            let n = ring.capacity.min(MODEL_CAPACITY);
            // An array value has no model type.
            let payload = ch
                .payload
                .as_ref()
                .filter(|t| !matches!(t, Ty::Array { .. }));
            let worked = ch.buffer.as_ref().is_some_and(|b| b.by.is_some());
            Some((ch.name.as_str(), n, payload, worked))
        })
        .collect();
    let most = |worked: bool| {
        buffered
            .iter()
            .filter(|(_, _, _, w)| *w == worked)
            .map(|(_, n, _, _)| *n)
            .max()
    };
    let mut out = Vec::new();
    if let Some(cap) = most(false) {
        let bounded = |lo: i128| {
            TypeExpr::plain(Type::BoundedInt {
                lo: Expr::Int(lo),
                hi: Expr::Int(cap.into()),
            })
        };
        let field = |ty, name: &str| Field {
            ty,
            ids: vec![Declarator::scalar(name.to_owned())],
        };
        out.push(GlobalDecl::Type(TypeDef {
            ty: TypeExpr::plain(Type::Struct(vec![
                field(bounded(0), "length"),
                field(TypeExpr::plain(Type::Bool), "signalled"),
                field(bounded(1), "capacity"),
            ])),
            ids: vec![Declarator::scalar("queue".to_owned())],
        }));
    }
    if let Some(cap) = most(true) {
        out.extend(steps::decls(cap));
    }
    let value = |e| FieldInit {
        name: None,
        value: Initializer::Expr(e),
    };
    for (c, n, payload, worked) in buffered {
        if worked {
            out.push(steps::ring(c, n));
        } else {
            // A zeroed ring: empty, and asking to be notified.
            out.push(GlobalDecl::Var(VarDecl {
                ty: TypeExpr::plain(Type::Named("queue".to_owned())),
                ids: vec![DeclId {
                    decl: Declarator::scalar(queue(c)),
                    init: Some(Initializer::List(vec![
                        value(Expr::Int(0)),
                        value(Expr::Bool(false)),
                        value(Expr::Int(n.into())),
                    ])),
                }],
            }));
        }
        out.push(GlobalDecl::Var(VarDecl::single(
            TypeExpr::plain(Type::Bool),
            pend(c),
            None,
        )));
        if let Some(t) = payload {
            out.push(GlobalDecl::Var(VarDecl {
                ty: TypeExpr::plain(uppaal_type(tenv, t)),
                ids: vec![DeclId {
                    decl: Declarator {
                        name: values(c),
                        array: vec![ArrayDim::Size(Expr::Int(n.into()))],
                    },
                    init: None,
                }],
            }));
        }
    }
    out
}

/// `guard`, and `extra` with it.
fn and(guard: Option<String>, extra: &str) -> String {
    match guard {
        Some(g) => format!("({g}) && ({extra})"),
        None => extra.to_owned(),
    }
}

/// A send of `value` on `c`: Send, which enqueues it and claims the
/// request, and Loss, on a full ring; complementary guards, so the template
/// stays deterministic.
pub(super) fn send(
    c: &str,
    guard: Option<String>,
    value: Option<String>,
) -> [(String, Option<String>); 2] {
    let q = queue(c);
    let p = pend(c);
    let store = value.map_or_else(String::new, |v| {
        format!("{}[{q}.length] = {v}, ", values(c))
    });
    [
        (
            and(guard.clone(), &format!("{q}.length < {q}.capacity")),
            Some(format!(
                "{store}{q}.length = {q}.length + 1, {p} = {p} || !{q}.signalled, {q}.signalled = true"
            )),
        ),
        (and(guard, &format!("{q}.length == {q}.capacity")), None),
    ]
}

/// A receive on `c`, of `n` slots, into `binder` if it has one and the
/// queue holds values: the head taken, the rest shifted down.
pub(super) fn recv(
    c: &str,
    guard: Option<String>,
    binder: Option<&str>,
    n: u64,
) -> (String, String) {
    let q = queue(c);
    let v = values(c);
    let mut update = Vec::new();
    if let Some(x) = binder {
        update.push(format!("{x} = {v}[0]"));
        update.extend((1..n).map(|i| format!("{v}[{}] = {v}[{i}]", i - 1)));
    }
    update.push(format!("{q}.length = {q}.length - 1"));
    (
        and(guard, &format!("{AWAKE} && {}", ready(c))),
        update.join(", "),
    )
}

/// Channel `c`'s capacity in the model.
pub(super) fn capacity(ring: &Ring) -> u64 {
    ring.capacity.min(MODEL_CAPACITY)
}

/// The buffered channel `edge` receives on, if any.
pub(super) fn receives(names: ProgramView<'_>, edge: &Edge) -> Option<ChanId> {
    match &edge.label {
        Some(Label::Event(Event::Comm(Comm::Recv { chan, .. })))
            if names.chan(*chan).buffer.is_some() =>
        {
            Some(*chan)
        }
        _ => None,
    }
}

/// What a program's model needs of the buffered channels.
pub(super) struct Buffered {
    /// The ones it receives on, in either graph.
    pub(super) received: BTreeSet<ChanId>,
    /// Each one's capacity in the model.
    pub(super) capacity: BTreeMap<ChanId, u64>,
}

impl Buffered {
    pub(super) fn of(
        names: ProgramView<'_>,
        graphs: [&Ccfg; 2],
        rings: &IdVec<ChanId, Option<Ring>>,
    ) -> Self {
        Self {
            received: graphs
                .iter()
                .flat_map(|g| g.edges.iter())
                .filter_map(|e| receives(names, e))
                .collect(),
            capacity: rings
                .iter_enumerated()
                .filter_map(|(c, r)| Some((c, capacity(r.as_ref()?))))
                .collect(),
        }
    }
}

/// `bool awake = false;`: after `init` the PD waits to be notified.
pub(super) fn awake_decl() -> ProcLocalDecl {
    ProcLocalDecl::Var(VarDecl::single(
        TypeExpr::plain(Type::Bool),
        AWAKE,
        Some(Expr::Bool(false)),
    ))
}

/// At location `id` of the notified graph, with buffered arms `arms`: park,
/// when no arm is enabled, asking where the C's tests of those arms ask
/// ([`asks`]); wake, on a pending notification on any channel in
/// `received`, delivering them all.
pub(super) fn park_and_wake(
    id: &str,
    arms: &[&Edge],
    names: ProgramView<'_>,
    func: &Func<'_>,
    received: &BTreeSet<ChanId>,
) -> [Transition; 2] {
    let mut enabled = Vec::new();
    let mut ask = BTreeSet::new();
    for edge in arms {
        let Some(chan) = receives(names, edge) else {
            continue;
        };
        let guard = edge
            .guard
            .as_ref()
            .map(|g| func.guard(names, edge.process, g));
        enabled.push(format!("!({})", and(guard, &ready(&names.chan(chan).name))));
        ask.extend(asks(names, chan, edge.guard.as_ref()));
    }
    let park = Transition {
        source: id.to_owned(),
        target: id.to_owned(),
        select: None,
        guard: Some(format!("{AWAKE} && {}", enabled.join(" && "))),
        sync: None,
        update: Some(
            once(format!("{AWAKE} = false"))
                .chain(ask)
                .collect::<Vec<_>>()
                .join(", "),
        ),
    };
    let pending: Vec<String> = received
        .iter()
        .map(|c| pend(&names.chan(*c).name))
        .collect();
    let wake = Transition {
        source: id.to_owned(),
        target: id.to_owned(),
        select: None,
        guard: Some(format!("!{AWAKE} && ({})", pending.join(" || "))),
        sync: None,
        update: Some(
            once(format!("{AWAKE} = true"))
                .chain(pending.iter().map(|p| format!("{p} = false")))
                .collect::<Vec<_>>()
                .join(", "),
        ),
    };
    [park, wake]
}

/// The park's updates for an arm that receives on `chan` under `guard`:
/// the rings its test in the C asks on when it fails.
///
/// With no guard the receive finds its ring empty and asks on it. A guard
/// of `ready`s alone (a join, `wfcheck/recv_head.rs`) is tested left to
/// right, the receive after it, and the test stops at the first empty ring,
/// which is the one it asks on: a ring that holds a value is not asked on,
/// so its sender's next send notifies nobody, and the model must not show
/// a wake-up there. Any other guard is outside what the head check accepts;
/// it is taken to ask on its own ring and on every ring it reads.
fn asks(names: ProgramView<'_>, chan: ChanId, guard: Option<&tast::Expr>) -> Vec<String> {
    let name = |c: &ChanId| names.chan(*c).name.as_str();
    let always = |c: &ChanId| format!("{}.signalled = false", queue(name(c)));
    let Some(guard) = guard else {
        return vec![always(&chan)];
    };
    let Some(mut rings) = join(guard) else {
        let mut read = BTreeSet::from([chan]);
        reads(guard, &mut read);
        return read.iter().map(always).collect();
    };
    if !rings.contains(&chan) {
        rings.push(chan);
    }
    (0..rings.len())
        .map(|i| {
            let q = queue(name(&rings[i]));
            let first_empty = rings[..i]
                .iter()
                .map(|r| ready(name(r)))
                .chain(once(format!("{q}.length == 0")))
                .collect::<Vec<_>>()
                .join(" && ");
            format!("{q}.signalled = {q}.signalled && !({first_empty})")
        })
        .collect()
}

/// The out-edges of `l` that wait on a buffered channel: its receives but
/// for a take (`ccfg/ready.rs`), which is a step and parks nothing.
pub(super) fn buffered_arms<'g>(
    names: ProgramView<'_>,
    ccfg: &'g Ccfg,
    l: Location,
) -> Vec<&'g Edge> {
    ccfg.out_edges(l)
        .filter(|e| e.blocks() && receives(names, e).is_some())
        .collect()
}
