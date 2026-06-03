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
    pub sender: String,
    /// Receiver (right) endpoint.
    ///
    /// For `SyncUni`/`AsyncUni`, this PD receives the communication.
    /// For `AsyncBi`, this is the right-hand PD in the declaration.
    pub receiver: String,
    /// Backing memory region name for async channels with a `via buf` clause.
    ///
    /// `None` — signal only, no shared memory.
    pub buffer: Option<String>,
    /// Slot type for a typed buffer (`via buf<Type>`).
    ///
    /// `Some(T)` — slots are sized by `sizeof(T)`.
    /// `None` — raw buffer (when `buffer` is `Some`) or not applicable (when `buffer` is `None`).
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

impl fmt::Display for ChannelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChannelKind::SyncUni => write!(f, "synchronous unidirectional"),
            ChannelKind::AsyncUni => write!(f, "asynchronous unidirectional"),
            ChannelKind::AsyncBi => write!(f, "asynchronous bidirectional"),
        }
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
                name: cut_err(identifier)
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                sender_offset: offset_of(full_input),
                sender: cut_err(identifier)
                    .context(StrContext::Label("source protection domain")),
                _: cut_err((ws, reserved(symbol::CHANNEL_UNI), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("-->"))),
                receiver_offset: offset_of(full_input),
                receiver: cut_err(identifier)
                    .context(StrContext::Label("target protection domain")),
                buffer: "".value(None),
                payload: "".value(None),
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

        (
            ws,
            opt(reserved(keyword::ASYNC)),
            ws,
            reserved(keyword::CHAN),
            ws,
        )
            .parse_next(input)?;

        // After Chan keyword, commit
        let name = cut_err(identifier)
            .context(StrContext::Label("channel name"))
            .parse_next(input)?;
        cut_err((ws, '=', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral('=')))
            .parse_next(input)?;

        let sender_offset = offset_of(full_input).parse_next(input)?;
        let sender = cut_err(identifier)
            .context(StrContext::Label("first protection domain"))
            .parse_next(input)?;
        let kind = cut_err(delimited(
            ws,
            alt((
                reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
            )),
            ws,
        ))
        .context(StrContext::Label("channel notation"))
        .context(StrContext::Expected(StrContextValue::Description(
            "'<->' or '-->'",
        )))
        .parse_next(input)?;
        let receiver_offset = offset_of(full_input).parse_next(input)?;
        let receiver = cut_err(identifier)
            .context(StrContext::Label("second protection domain"))
            .parse_next(input)?;

        // Parse the via clause atomically so buffer and payload are always consistent:
        // payload is only Some when buffer is also Some.
        ws.parse_next(input)?;
        let via = opt(preceded(
            (reserved(keyword::VIA), ws),
            (
                identifier,
                opt(delimited(('<', ws), parse_types, (ws, '>'))),
            ),
        ))
        .context(StrContext::Label(
            "channel buffer with optional payload type",
        ))
        .parse_next(input)?;
        let (buffer, payload) = match via {
            Some((buf, pay)) => (Some(buf), pay),
            None => (None, None),
        };

        opt((";", ws)).parse_next(input)?;
        let span = start..(full_input.len() - input.len());

        Ok(ChannelDecl {
            kind,
            name,
            sender,
            receiver,
            buffer,
            payload,
            sender_offset,
            receiver_offset,
            span,
        })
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
        assert_eq!(r.sender, "producer");
        assert_eq!(r.receiver, "consumer");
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
            assert_eq!(r.sender, "pd_a");
            assert_eq!(r.receiver, "pd_b");
            assert_eq!(r.buffer, None);
            assert_eq!(r.payload, None);
        }
    }

    #[test]
    fn test_parse_async_channel_unidirectional() {
        let input = "Chan tx = sender --> receiver;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncUni);
        assert_eq!(r.name, "tx");
        assert_eq!(r.sender, "sender");
        assert_eq!(r.receiver, "receiver");
        assert_eq!(r.buffer, None);
        assert_eq!(r.payload, None);
    }

    #[test]
    fn test_parse_async_channel_raw_buffer() {
        let input = "Chan c = pd1 --> pd2 via buf;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, Some("buf".to_string()));
        assert_eq!(r.payload, None);
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_primitive() {
        let input = "Chan c = pd1 --> pd2 via buf<uint32>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, Some("buf".to_string()));
        assert_eq!(r.payload, Some(Type::Primitive(PrimitiveType::UInt32)));
    }

    #[test]
    #[ignore = "Struct type resolution not yet implemented"]
    fn test_parse_async_channel_typed_buffer_struct() {
        let input = "Chan c = pd1 --> pd2 via ring_buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, Some("ring_buf".to_string()));
        assert_eq!(r.payload, Some(Type::Struct("Packet".to_string())));
    }

    #[test]
    #[ignore = "Struct type resolution not yet implemented"]
    fn test_parse_async_channel_bidirectional_typed_buffer() {
        let input = "Chan c = pd1 <-> pd2 via buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(r.buffer, Some("buf".to_string()));
        assert_eq!(r.payload, Some(Type::Struct("Packet".to_string())));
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
        assert_eq!(r.payload, None);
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
        assert_eq!(r.payload, None);
        assert_eq!(remaining, "via <uint32>"); // backtracked fully, nothing consumed
    }
}
