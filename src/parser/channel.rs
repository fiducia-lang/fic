use winnow::combinator::{alt, cut_err, delimited, opt, preceded, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use crate::parser::types::parse_types;

use super::ast::{ChannelDecl, ChannelKind};
use super::lexer::{identifier, keyword, offset_of, reserved, symbol, ws, PResult};

/// Parse a sync channel declaration (infix only)
/// 'Sync' 'Chan' ID '=' pdId '-->' pdId ';'?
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
                pd_a_offset: offset_of(full_input),
                pd_a: cut_err(identifier)
                    .context(StrContext::Label("source protection domain")),
                _: cut_err((ws, reserved(symbol::CHANNEL_UNI), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("-->"))),
                pd_b_offset: offset_of(full_input),
                pd_b: cut_err(identifier)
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

/// Parse an async channel declaration (uni or bidirectional, infix only)
/// 'Async'? 'Chan' ID '=' pdId ('<->' | '-->') pdId ';'?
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
                name: cut_err(identifier)
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                pd_a_offset: offset_of(full_input),
                pd_a: cut_err(identifier)
                    .context(StrContext::Label("first protection domain")),
                kind: cut_err(delimited(ws, alt((
                    reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                    reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
                )), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::Description("'<->' or '-->'"))),
                pd_b_offset: offset_of(full_input),
                pd_b: cut_err(identifier)
                    .context(StrContext::Label("second protection domain")),
                _: ws,
                buffer: opt(preceded((reserved(keyword::VIA),ws), (identifier, opt(delimited(('<',ws), parse_types, (ws, '>'))))))
                    .context(StrContext::Label("channel buffer with optional payload format")),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse any channel declaration (dispatches to sync or async).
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
        assert_eq!(r.pd_a, "producer");
        assert_eq!(r.pd_b, "consumer");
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
            assert_eq!(r.pd_a, "pd_a");
            assert_eq!(r.pd_b, "pd_b");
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
        assert_eq!(r.pd_a, "sender");
        assert_eq!(r.pd_b, "receiver");
        assert_eq!(r.buffer, None);
    }

    #[test]
    fn test_parse_async_channel_raw_buffer() {
        let input = "Chan c = pd1 --> pd2 via buf;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, Some(("buf".to_string(), None)));
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_primitive() {
        let input = "Chan c = pd1 --> pd2 via buf<uint32>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some((
                "buf".to_string(),
                Some(Type::Primitive(PrimitiveType::UInt32))
            ))
        );
    }

    #[test]
    #[ignore = "Struct type resolution not yet implemented"]
    fn test_parse_async_channel_typed_buffer_struct() {
        let input = "Chan c = pd1 --> pd2 via ring_buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some((
                "ring_buf".to_string(),
                Some(Type::Struct("Packet".to_string()))
            ))
        );
    }

    #[test]
    #[ignore = "Struct type resolution not yet implemented"]
    fn test_parse_async_channel_bidirectional_typed_buffer() {
        let input = "Chan c = pd1 <-> pd2 via buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(
            r.buffer,
            Some(("buf".to_string(), Some(Type::Struct("Packet".to_string()))))
        );
    }
}
