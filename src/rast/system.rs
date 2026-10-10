//! The `.fis` declarations, resolved: memory regions, protection domains,
//! channels, structs, consts and the `System =` composition.
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries the vaddr the buffer is mapped at in that PD.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{Address, ChannelKind, PageSize, SecurityLabel};

use super::id::{MrId, PdId, ProgId};
use super::{Expr, TypeRef};

/// A shared memory region.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegion {
    /// Its name.
    pub name: String,
    /// Security label.
    pub label: SecurityLabel,
    /// Size in bytes.
    pub size: Address,
    /// Page size.
    pub page_size: PageSize,
    /// Fixed physical address, if any.
    pub phys_addr: Option<Address>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Pd {
    /// Its name.
    pub name: String,
    /// Scheduling priority.
    pub priority: u8,
    /// The IRQ it handles, if any.
    pub irq: Option<u16>,
    /// Scheduling budget.
    pub budget: u32,
    /// Scheduling period.
    pub period: u32,
    /// The program implementing it, if a `.fi` does.
    pub program: Option<ProgId>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A channel between two protection domains.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    /// Its name.
    pub name: String,
    /// Synchrony and direction.
    pub kind: ChannelKind,
    /// The sending end.
    pub sender: ChannelEnd,
    /// The receiving end.
    pub receiver: ChannelEnd,
    /// The shared buffer, if the channel has one.
    pub buffer: Option<Buffer>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// One end of a channel.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ChannelEnd {
    /// The protection domain at this end.
    pub pd: PdId,
    /// Where the buffer is mapped in that PD; `None` without a buffer.
    pub vaddr: Option<u64>,
}

/// A channel's shared buffer.
#[derive(Debug, Clone, Serialize)]
pub struct Buffer {
    /// The memory region backing it.
    pub region: MrId,
    /// The payload type, if declared.
    pub payload: Option<TypeRef>,
}

/// A struct, system or program-local.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A struct field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: TypeRef,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A system const. Its value is folded in `tast`.
#[derive(Debug, Clone, Serialize)]
pub struct Const {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Its value as written, references resolved.
    pub value: Expr,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// `System = pd1 ||| pd2 ...`.
#[derive(Debug, Clone, Serialize)]
pub struct Composition {
    /// The members, in order.
    pub pds: Vec<PdId>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}
