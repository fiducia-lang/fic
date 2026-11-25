use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, RwLock},
};

use crate::tyast;

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum IntTy {
    Int64,
    Int32,
    Int16,
    Int8,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum UIntTy {
    UInt64,
    UInt32,
    UInt16,
    UInt8,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum FloatTy {
    Single,
    Double,
    Quad,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ArrayTy {
    pub len: u64,
    pub ty: Arc<Typ>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct PointerTy {
    pub ty: Arc<Typ>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum Typ {
    Void,
    Bool,
    SChar,
    UChar,
    Mapping(MappingTy),
    MemoryRegion(MemoryRegionTy),
    ProtectionDomain,
    Channel(ChannelTy),
    System,
    Import,
    Event(EventTy),
    Process,
    Integer(IntTy),
    UInteger(UIntTy),
    Float(FloatTy),
    Array(ArrayTy),
    Pointer(PointerTy),
    Function(FunctionTy),
    Struct(StructTy),
    Unknown(InferTy),
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum InferTy {
    Integer,
    Float,
    Unknown,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct FunctionTy {
    pub ret: Rc<RefCell<Typ>>,
    pub args: Rc<[Typ]>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct EventTy {
    pub carriers: Rc<[Typ]>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct StructField {
    pub name: Rc<str>,
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct StructTy {
    pub fields: Rc<[StructField]>,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum SecurityLabel {
    /// Low-security (public) data.
    Low,
    /// High-security (confidential) data.
    High,
}

impl From<tyast::SecurityLabel> for SecurityLabel {
    fn from(value: tyast::SecurityLabel) -> Self {
        match value {
            tyast::SecurityLabel::High => SecurityLabel::High,
            tyast::SecurityLabel::Low => SecurityLabel::Low,
        }
    }
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct MemoryRegionTy {
    pub security_label: SecurityLabel,
    pub size: u64,
    pub page_size: u64,
}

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

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct MappingTy {
    pub security_label: SecurityLabel,
    pub perms: u8,
}
