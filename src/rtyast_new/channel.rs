//! Type and value definitions for Channels.
use std::{cell::RefCell, rc::Rc};

use crate::{
    tyast::{self, ChannelDecl},
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum ChannelKind {
    /// Synchronous unidirectional: `Sync Chan a --> b`
    SyncUni,
    /// Asynchronous unidirectional: `[Async] Chan a --> b`
    AsyncUni,
    /// Asynchronous bidirectional: `[Async] Chan a <-> b`
    AsyncBi,
}

impl From<tyast::ChannelKind> for ChannelKind {
    fn from(value: tyast::ChannelKind) -> Self {
        match value {
            tyast::ChannelKind::AsyncBi => ChannelKind::AsyncBi,
            tyast::ChannelKind::SyncUni => ChannelKind::SyncUni,
            tyast::ChannelKind::AsyncUni => ChannelKind::AsyncUni,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ChannelTy {
    pub kind: ChannelKind,
    pub payload_typ: Option<Rc<RefCell<Typ>>>,
}

#[derive(Debug, Clone)]
pub struct ChannelValue {
    pub sender: String,
    pub receiver: String,
    pub buffer: Option<String>,
    pub capacity: Option<u64>,
}

pub fn build_channel(
    channel: &ChannelDecl,
    scope: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    (
        Some(Value::Channel(ChannelValue {
            sender: channel.sender.clone(),
            receiver: channel.receiver.clone(),
            buffer: channel.buffer.clone().map(|a| a.region.clone()),
            capacity: channel.buffer.clone().map(|a| a.capacity).flatten(),
        })),
        Rc::new(RefCell::new(Typ::Channel(ChannelTy {
            kind: channel.kind.into(),
            payload_typ: channel
                .payload
                .clone()
                .map(|a| scope.borrow_mut().get_type(a).unwrap()),
        }))),
    )
}
