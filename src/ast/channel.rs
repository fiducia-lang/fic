//! Channel declaration AST nodes for the Fiducia language.
//!
//! Represents `Chan`, `Async Chan`, and `Sync Chan` declarations from `.fis` files,
//! including optional `via buf<Type>` buffer annotations for async channels.

use serde::Serialize;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use super::types::{ArraySize, Type};

/// Backing memory buffer for an async channel (`via buf<Type>`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelBuffer {
    /// Name of the `MemoryRegion` that backs this channel.
    pub region: String,
    /// The slot type, `Σ(c)`: what the channel carries. Every buffer
    /// names one; a raw buffer is `via buf<byte>`.
    pub payload: Type,
    /// The ring's capacity, `via buf<T, N>`; without one, as many slots as
    /// fit in the region.
    pub capacity: Option<ArraySize>,
    /// The Pancake file that works the ring, `via buf<T, N> by "ring.pnk"`,
    /// as written; without one, filib's ring.
    pub by: Option<PathBuf>,
}

/// Channel declaration connecting two protection domains.
///
/// ## `Chan` Declaration (`.fis`)
///
/// Declares a communication channel between two protection domains. A
/// *signalling* channel carries no value (`c!`, `c?`); a *message-passing*
/// channel carries values of a type (`c!e`, `c?x`): a buffered channel, or a
/// `Sync Chan<T>`, whose call passes the value in the message registers.
///
/// | Form | Syntax | Direction | Kind |
/// |------|--------|-----------|------|
/// | Async bidirectional | `[Async] Chan name = sender <-> receiver;` | both ways | signalling |
/// | Async unidirectional | `[Async] Chan name = sender --> receiver;` | sender → receiver only | signalling |
/// | Sync unidirectional | `Sync Chan name = sender --> receiver;` | sender → receiver only | a protected procedure call, signalling |
/// | Sync with a value | `Sync Chan<T> name = sender --> receiver;` | sender → receiver only | a protected procedure call carrying a `T` |
/// | Buffered | `[Async] Chan name = sender --> receiver via region<T>;` | sender → receiver only | message passing, a FIFO of `T` |
///
/// The `Async` keyword is optional for async channels; `Chan` without `Sync` is always async.
/// Only an async `-->` channel has a buffer (`via region<T>`); `<->` and `Sync` carry none,
/// and only `Sync` takes `<T>`.
/// The trailing `;` is optional.
///
/// ```text
/// Chan link = client <-> server;            // signalling, both ways
/// Chan tx = producer --> consumer;          // signalling, one way
/// Async Chan out = sender --> recv;         // explicit async keyword
/// Sync Chan rpc = caller --> handler;       // signalling, synchronous
/// Chan pkt = producer --> consumer via buf<Packet>;  // buffered
/// ```
///
/// Language reference: [Channel Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/channels.html).
#[derive(Debug, Clone, Serialize)]
pub struct ChannelDecl {
    /// Channel kind (sync/async, uni/bidirectional).
    pub kind: ChannelKind,
    /// Channel name.
    pub name: String,
    /// Sender (left) endpoint.
    ///
    /// For `SyncUni`/`AsyncUni`, this PD initiates the communication.
    /// For `AsyncBi`, this is the left-hand PD in the declaration.
    pub sender: String,
    /// Receiver (right) endpoint.
    ///
    /// For `SyncUni`/`AsyncUni`, this PD receives the communication.
    /// For `AsyncBi`, this is the right-hand PD in the declaration.
    pub receiver: String,
    /// Optional backing memory buffer (`via buf` / `via buf<Type>`).
    ///
    /// `None` — signal only, no shared memory.
    pub buffer: Option<ChannelBuffer>,
    /// The value a `Sync Chan<T>` carries, in the message registers; `None`
    /// for every other channel, whose value (if any) is its buffer's.
    pub payload: Option<Type>,
    /// Byte offset of `sender` identifier in the source.
    pub sender_offset: usize,
    /// Byte offset of `receiver` identifier in the source.
    pub receiver_offset: usize,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// The kind of inter-PD channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChannelKind {
    /// Synchronous unidirectional: `Sync Chan a --> b`
    SyncUni,
    /// Asynchronous unidirectional: `[Async] Chan a --> b`
    AsyncUni,
    /// Asynchronous bidirectional: `[Async] Chan a <-> b`
    AsyncBi,
}

impl Display for ChannelKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            ChannelKind::SyncUni => write!(f, "synchronous unidirectional"),
            ChannelKind::AsyncUni => write!(f, "asynchronous unidirectional"),
            ChannelKind::AsyncBi => write!(f, "asynchronous bidirectional"),
        }
    }
}

impl Display for ChannelDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "kind: {}, {} → {}",
            self.kind, self.sender, self.receiver
        )
    }
}
