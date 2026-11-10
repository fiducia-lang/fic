//! Channel declaration AST nodes for the Fiducia language.
//!
//! Represents `Chan`, `Async Chan`, and `Sync Chan` declarations from `.fis` files,
//! including optional `via buf<Type>` buffer annotations for async channels.

use serde::Serialize;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;

use super::types::Type;

/// Backing memory buffer for an async channel (`via buf<Type>`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelBuffer {
    /// Name of the `MemoryRegion` that backs this channel.
    pub region: String,
    /// The slot type, `Σ(c)`: what the channel carries. Every buffer
    /// names one; a raw buffer is `via buf<byte>`.
    pub payload: Type,
}

/// A channel between two protection domains, `[Sync|Async] Chan name = a --> b [via region<T>];`
/// or `[Async] Chan name = a <-> b;`.
///
/// The language reference has its forms and rules:
/// [Channel Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/channels.html).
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
