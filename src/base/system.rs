//! The `.fis` declarations resolution fixes and typing never changes: a
//! channel's ends, its buffer and the buffer's mappings, a program's
//! mappings, and the `System =` composition. Memory regions and protection
//! domains are the AST's own nodes.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{Permission, SecurityLabel};

use super::id::{MappingId, MrId, PdId};

/// One end of a channel.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ChannelEnd {
    /// The protection domain at this end.
    pub pd: PdId,
    /// This end's channel id in that PD: what its `notified(ch)` receives.
    /// Deprecated, with `ids.rs`: Microkit's, not the language's.
    pub id: u32,
}

/// Which endpoint of a channel a protection domain holds (Microkit's
/// word). On a bidirectional channel both endpoints send and receive; the
/// endpoint records which was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Endpoint {
    /// The channel's sending end.
    Sender,
    /// The channel's receiving end.
    Receiver,
}

/// A channel's shared buffer, and its mapping at each end, in the
/// environment's mapping arena.
#[derive(Debug, Clone, Serialize)]
pub struct Buffer {
    /// The memory region backing it.
    pub region: MrId,
    /// Its mapping in the sender's protection domain.
    pub sender: MappingId,
    /// Its mapping in the receiver's protection domain.
    pub receiver: MappingId,
}

impl Buffer {
    /// The permissions of the buffer's mapping at either end: `rw` at both,
    /// the sender writing slots and the receiver clearing each slot's flag
    /// as it reads it. An `r` receiver needs a ring the receive side never
    /// writes.
    pub const PERMS: Permission = Permission::RW;

    /// Its mapping at `end`.
    #[must_use]
    pub fn mapping(&self, end: Endpoint) -> MappingId {
        match end {
            Endpoint::Sender => self.sender,
            Endpoint::Receiver => self.receiver,
        }
    }
}

/// A memory mapping: a region in one protection domain's address space.
#[derive(Debug, Clone, Serialize)]
pub struct Mapping {
    /// The protection domain whose address space it is in.
    pub pd: PdId,
    /// Its name.
    pub name: String,
    /// The region it maps.
    pub region: MrId,
    /// Its virtual address, written or allocated (`layout.rs`).
    pub vaddr: u64,
    /// Whether the vaddr was written, and so is checked, not allocated.
    pub pinned: bool,
    /// Access permissions.
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Security label.
    pub label: SecurityLabel,
    /// Whether a body reads `m.paddr`: the loader then patches the region's
    /// physical address into the PD, under `<m>_paddr`. What the C unit
    /// defines and the SDF patches; deprecated with them.
    pub paddr_read: bool,
    /// Byte span: the mapping's in the `.fi`, a channel buffer's channel's
    /// in the `.fis`.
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
