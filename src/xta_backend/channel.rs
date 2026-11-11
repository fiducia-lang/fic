//! Channels in the model: a `Sync` channel is a native UPPAAL `chan`; a
//! one-way async channel is relayed by the `ChannelAutogen` template, a send
//! setting a flag the receiver's handshake clears, and a two-way one is two
//! one-way halves. A buffered channel is a queue instead (`queue`).

use crate::ast::ChannelKind;
use crate::base::PdId;
use crate::tast::{Channel, TyEnv};

use super::xta::{
    GlobalDecl, Location, LocationKind, Nta, ProcLocalDecl, Template, Transition, Type, TypeExpr,
    VarDecl,
};

/// Add the global declaration line(s) for one Fiducia channel.
pub(super) fn transpile_channel(nta: &mut Nta, tenv: &TyEnv, ch: &Channel, ch_b: &mut Template) {
    if ch.buffer.is_some() {
        // Its queue is declared with the others (`queue::decls`).
        return;
    }
    match ch.kind {
        // Unbuffered and synchronous: a UPPAAL rendezvous.
        ChannelKind::SyncUni => nta.global_declarations.push(chan_decl(&ch.name)),
        ChannelKind::AsyncUni => relay(nta, &ch.name, ch_b),
        ChannelKind::AsyncBi => {
            relay(nta, &toward(tenv, ch, ch.receiver.pd), ch_b);
            relay(nta, &toward(tenv, ch, ch.sender.pd), ch_b);
        }
    }
}

/// The unidirectional half of async channel `ch` that delivers to `pd`: the
/// channel itself if it is unidirectional, `<c>_to_<pd>` if bidirectional.
pub(super) fn toward(tenv: &TyEnv, ch: &Channel, pd: PdId) -> String {
    match ch.kind {
        ChannelKind::AsyncBi => format!("{}_to_{}", ch.name, tenv.pds[pd].name),
        _ => ch.name.clone(),
    }
}

/// One unidirectional async channel `half`, relayed by the channel template:
/// a send on `<h>_send` sets `<h>_rx`; while it is set, the relay offers
/// `<h>_recv` to the receiver and clears it.
fn relay(nta: &mut Nta, half: &str, ch_b: &mut Template) {
    let (offer, take, flag) = (
        format!("{half}_send"),
        format!("{half}_recv"),
        format!("{half}_rx"),
    );
    nta.global_declarations.push(chan_decl(&offer));
    nta.global_declarations.push(chan_decl(&take));
    ch_b.declarations.push(ProcLocalDecl::Var(VarDecl::single(
        TypeExpr::plain(Type::Bool),
        &flag,
        None,
    )));
    let id = &ch_b.init;
    ch_b.transitions.push(self_loop(
        id,
        None,
        format!("{offer}?"),
        format!("{flag} := 1"),
    ));
    ch_b.transitions.push(self_loop(
        id,
        Some(flag.clone()),
        format!("{take}!"),
        format!("{flag} := 0"),
    ));
}

/// A relay transition of the channel template.
fn self_loop(id: &str, guard: Option<String>, sync: String, update: String) -> Transition {
    Transition {
        source: id.to_owned(),
        target: id.to_owned(),
        select: None,
        guard,
        sync: Some(sync),
        update: Some(update),
    }
}

/// `chan <name>;` — a global channel declaration.
fn chan_decl(name: &str) -> GlobalDecl {
    GlobalDecl::Var(VarDecl::single(TypeExpr::plain(Type::Chan), name, None))
}

pub(super) fn transpile_channel_template() -> Template {
    one_location(
        "ChannelAutogen".to_owned(),
        "InitChannel".to_owned(),
        Vec::new(),
    )
}

/// A template whose automaton is the single location `init`, named `Init`.
fn one_location(name: String, init: String, declarations: Vec<ProcLocalDecl>) -> Template {
    Template {
        name,
        params: Vec::new(),
        declarations,
        locations: vec![Location {
            id: init.clone(),
            name: "Init".to_string(),
            invariant: None,
            kind: LocationKind::Normal,
        }],
        init,
        transitions: Vec::new(),
    }
}
