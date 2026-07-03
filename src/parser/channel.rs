//! Channel declaration parsers for the Fiducia language.
//!
//! This module parses `Chan`, `Async Chan`, and `Sync Chan` declarations from `.fis` files,
//! including optional `via buf<Type>` buffer annotations for async channels.

use serde::Serialize;
use std::fmt;
use std::ops::Range;

use winnow::combinator::{alt, cut_err, delimited, opt, preceded, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use super::{identifier, keyword, offset_of, parse_types, reserved, symbol, ws, PResult};

use super::types::Type;

/// Backing memory buffer for an async channel (`via buf` / `via buf<Type>`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelBuffer {
    /// Name of the `MemoryRegion` that backs this channel.
    pub region: String,
    /// Optional slot type (`via buf<Type>`).
    ///
    /// `Some(T)` — the region is partitioned into slots of `sizeof(T)`.
    /// `None` — raw buffer; one untyped slot.
    pub payload: Option<Type>,
}

/// One end of a channel: the protection domain at that end and the per-PD
/// channel id it uses. Mirrors the SDF `ChannelEnd { pd, id }` shape.
///
/// `id` is `None` after parsing and filled by the
/// [`allocate_channel_ids`](crate::pass::allocate::allocate_channel_ids) pass
/// once the AST is clean. It is `#[serde(skip)]`ped: the `--emit=ast` dump runs
/// before allocation, so a serialized id would always be `null`.
#[derive(Debug, Clone, Serialize)]
pub struct Endpoint {
    /// Protection domain at this end of the channel.
    pub pd: String,
    /// Per-PD channel id, assigned by the allocate pass (`None` until then).
    #[serde(skip)]
    pub id: Option<u32>,
    /// Byte offset of the PD identifier in the source (for diagnostics).
    pub offset: usize,
}

/// Channel declaration connecting two protection domains.
///
/// ## `Chan` Declaration (`.fis`)
///
/// Declares a communication channel between two protection domains.
/// Three forms are available:
///
/// | Form | Syntax | Direction | Delivery |
/// |------|--------|-----------|---------|
/// | Async bidirectional | `[Async] Chan name = sender <-> receiver;` | both ways | async notify |
/// | Async unidirectional | `[Async] Chan name = sender --> receiver;` | sender → receiver only | async notify |
/// | Sync unidirectional | `Sync Chan name = sender --> receiver;` | sender → receiver only | sync call/reply |
///
/// The `Async` keyword is optional for async channels; `Chan` without `Sync` is always async.
/// The trailing `;` is optional.
///
/// ```text
/// Chan link = client <-> server;       // async bidirectional
/// Chan tx = producer --> consumer;     // async unidirectional
/// Async Chan out = sender --> recv;    // explicit async keyword
/// Sync Chan rpc = caller --> handler;  // synchronous call
/// ```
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
    pub sender: Endpoint,
    /// Receiver (right) endpoint.
    ///
    /// For `SyncUni`/`AsyncUni`, this PD receives the communication.
    /// For `AsyncBi`, this is the right-hand PD in the declaration.
    pub receiver: Endpoint,
    /// Optional backing memory buffer (`via buf` / `via buf<Type>`).
    ///
    /// `None` — signal only, no shared memory.
    pub buffer: Option<ChannelBuffer>,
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

impl fmt::Display for ChannelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChannelKind::SyncUni => write!(f, "synchronous unidirectional"),
            ChannelKind::AsyncUni => write!(f, "asynchronous unidirectional"),
            ChannelKind::AsyncBi => write!(f, "asynchronous bidirectional"),
        }
    }
}

/// Parse a channel endpoint: the PD identifier plus its source offset,
/// captured together into an [`Endpoint`]. `id` is left `None` — the
/// allocate pass fills it once the AST is clean.
fn endpoint<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Endpoint> + 'i {
    move |input: &mut &'i str| {
        let offset = offset_of(full_input).parse_next(input)?;
        identifier
            .map(move |pd: &str| Endpoint {
                pd: pd.to_string(),
                id: None,
                offset,
            })
            .parse_next(input)
    }
}

/// Parse a sync channel declaration (infix only).
///
/// ```text
/// Sync Chan name = pdA --> pdB;
/// ```
///
/// Sync channels carry synchronous call/reply semantics. Only unidirectional (`-->`) is supported.
/// The trailing `;` is optional.
fn sync_channel_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ChannelDecl {
                kind: "".value(ChannelKind::SyncUni),
                _: (reserved(keyword::SYNC), ws, reserved(keyword::CHAN), ws),

                // After Sync Chan, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                sender: cut_err(endpoint(full_input))
                    .context(StrContext::Label("source protection domain")),
                _: cut_err((ws, reserved(symbol::CHANNEL_UNI), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("-->"))),
                receiver: cut_err(endpoint(full_input))
                    .context(StrContext::Label("target protection domain")),
                buffer: "".value(None),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse an async channel declaration (uni or bidirectional, infix only).
///
/// ```text
/// [Async] Chan name = pdA <-> pdB;                    // bidirectional, signal only
/// [Async] Chan name = pdA --> pdB;                    // unidirectional, signal only
/// [Async] Chan name = pdA --> pdB via buf;            // with raw buffer
/// [Async] Chan name = pdA --> pdB via buf<Type>;      // with typed buffer
/// ```
///
/// The `Async` keyword is optional — `Chan` without `Sync` is always async.
/// The `via` clause is optional; when present it names the backing [`MemoryRegion`]
/// and optionally a slot type that partitions the region into typed slots.
/// The trailing `;` is optional.
fn async_channel_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ChannelDecl {
                _: (ws, opt(reserved(keyword::ASYNC)), ws),
                _: reserved(keyword::CHAN),
                _: ws,

                // After Chan keyword, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                sender: cut_err(endpoint(full_input))
                    .context(StrContext::Label("first protection domain")),
                kind: cut_err(delimited(ws, alt((
                    reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                    reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
                )), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::Description("'<->' or '-->'"))),
                receiver: cut_err(endpoint(full_input))
                    .context(StrContext::Label("second protection domain")),
                _: ws,
                buffer: opt(preceded(
                    (reserved(keyword::VIA), ws),
                    seq!(ChannelBuffer {
                        region: identifier.map(str::to_string),
                        payload: opt(delimited(('<', ws), parse_types, (ws, '>'))),
                    }),
                ))
                    .context(StrContext::Label("channel buffer with optional payload type")),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse any channel declaration — dispatches to sync or async based on the leading keyword.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            sync_channel_decl(full_input),
            async_channel_decl(full_input),
        ))
        .parse_next(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::{PrimitiveType, Type};

    #[test]
    fn test_parse_sync_channel() {
        let input = "Sync Chan notify = producer --> consumer;";
        let mut remaining = input;
        let r = sync_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::SyncUni);
        assert_eq!(r.name, "notify");
        assert_eq!(r.sender.pd, "producer");
        assert_eq!(r.receiver.pd, "consumer");
    }

    #[test]
    fn test_parse_async_channel_bidirectional() {
        // implicit and explicit Async keyword both accepted
        for input in &[
            "Chan ch1 = pd_a <-> pd_b;",
            "Async Chan ch1 = pd_a <-> pd_b;",
        ] {
            let mut remaining = *input;
            let r = async_channel_decl(input)(&mut remaining).unwrap();
            assert_eq!(r.kind, ChannelKind::AsyncBi);
            assert_eq!(r.sender.pd, "pd_a");
            assert_eq!(r.receiver.pd, "pd_b");
            assert_eq!(r.buffer, None);
        }
    }

    #[test]
    fn test_parse_async_channel_unidirectional() {
        let input = "Chan tx = sender --> receiver;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncUni);
        assert_eq!(r.name, "tx");
        assert_eq!(r.sender.pd, "sender");
        assert_eq!(r.receiver.pd, "receiver");
        assert_eq!(r.buffer, None);
    }

    #[test]
    fn test_parse_async_channel_raw_buffer() {
        let input = "Chan c = pd1 --> pd2 via buf;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: None
            })
        );
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_primitive() {
        let input = "Chan c = pd1 --> pd2 via buf<uint32>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: Some(Type::Primitive(PrimitiveType::UInt32)),
            })
        );
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_struct() {
        let input = "Chan c = pd1 --> pd2 via ring_buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "ring_buf".to_string(),
                payload: Some(Type::Struct("Packet".to_string())),
            })
        );
    }

    #[test]
    fn test_parse_async_channel_bidirectional_typed_buffer() {
        let input = "Chan c = pd1 <-> pd2 via buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: Some(Type::Struct("Packet".to_string())),
            })
        );
    }

    // Guard: payload requires a buffer — `<Type>` without `via buf` must not be silently
    // captured. The channel parses successfully up to `pd2`, leaves `<uint32>` unconsumed,
    // and the outer parser would then reject the leftover token.
    #[test]
    fn test_payload_without_buffer_not_captured() {
        let input = "Chan c = pd1 --> pd2 <uint32>";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, None);
        assert_eq!(remaining, "<uint32>"); // left unconsumed, not silently swallowed
    }

    // Guard: `via` without a following identifier must backtrack cleanly — the whole
    // `via <Type>` sequence is left unconsumed rather than partially consumed or
    // mistakenly producing `payload = Some`.
    #[test]
    fn test_via_without_identifier_backtracks() {
        let input = "Chan c = pd1 --> pd2 via <uint32>";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, None);
        assert_eq!(remaining, "via <uint32>"); // backtracked fully, nothing consumed
    }
}
