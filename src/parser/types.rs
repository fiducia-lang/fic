//! Parser for the Fiducia type grammar and information flow security labels.
//!
//! See [`crate::ast::types`] for the type system's AST node documentation
//! (primitives, page sizes, permissions, addresses) and
//! [`crate::ast::infoflow`] for the `SecurityLabel` type documentation.
//!
//! ```text
//! High MemoryRegion secret(0x1000);   // confidential
//! MemoryRegion public(0x1000);        // Low by default
//! ```

use winnow::ascii::dec_uint;
use winnow::combinator::{alt, delimited, opt};
use winnow::error::StrContext;
use winnow::Parser;

use super::lexer::{identifier, keyword, reserved, ws, Input, PResult};
use crate::ast::{ArraySize, PrimitiveType, SecurityLabel, Type};

/// Parse a security label keyword (`High` or `Low`).
pub fn security_label(input: &mut Input<'_>) -> PResult<SecurityLabel> {
    alt((
        reserved(keyword::HIGH).value(SecurityLabel::High),
        reserved(keyword::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}

/// Parse a single typed identifier in `ident: Type` form.
///
/// Returns `(Type, name)` — the canonical storage order used throughout
/// the AST — so callers get a `(Type, String)` pair without any
/// field-order gymnastics.
///
/// ```text
/// x: int        →  (Type::Primitive(Int), "x")
/// pkt: uint32   →  (Type::Primitive(UInt32), "pkt")
/// ```
pub fn typed_param(input: &mut Input<'_>) -> PResult<(Type, String)> {
    let (name, _, ty) = (identifier, (ws, ':', ws), parse).parse_next(input)?;
    Ok((ty, name.to_string()))
}

/// Parse a type expression, including an optional fixed-size array suffix.
///
/// ```text
/// Type     ::= BaseType ('[' ArrayLen ']')?
/// BaseType ::= int | int8 | int16 | int32 | int64
///            | uint | uint8 | uint16 | uint32 | uint64
///            | bool | byte | Address | StructName
/// ArrayLen ::= integer-literal | const-name
/// ```
pub fn parse(input: &mut Input<'_>) -> PResult<Type> {
    (
        base_type,
        opt(delimited((ws, '[', ws), array_size, (ws, ']'))),
    )
        .map(|(base, size)| match size {
            Some(size) => Type::Array {
                elem: Box::new(base),
                size,
            },
            None => base,
        })
        .parse_next(input)
}

/// Parse a fixed-size array length: an integer literal or a `const` name.
fn array_size(input: &mut Input<'_>) -> PResult<ArraySize> {
    alt((
        dec_uint.map(ArraySize::Lit),
        identifier.map(|name: &str| ArraySize::Named(name.to_string())),
    ))
    .context(StrContext::Label(
        "array length (integer literal or const name)",
    ))
    .parse_next(input)
}

/// Parse a base (non-array) type expression.
fn base_type(input: &mut Input<'_>) -> PResult<Type> {
    alt((
        alt((
            reserved(keyword::INT).value(Type::Primitive(PrimitiveType::Int)),
            reserved(keyword::INT8).value(Type::Primitive(PrimitiveType::Int8)),
            reserved(keyword::INT16).value(Type::Primitive(PrimitiveType::Int16)),
            reserved(keyword::INT32).value(Type::Primitive(PrimitiveType::Int32)),
            reserved(keyword::INT64).value(Type::Primitive(PrimitiveType::Int64)),
        ))
        .context(StrContext::Label("int type")),
        alt((
            reserved(keyword::UINT).value(Type::Primitive(PrimitiveType::UInt)),
            reserved(keyword::UINT8).value(Type::Primitive(PrimitiveType::UInt8)),
            reserved(keyword::UINT16).value(Type::Primitive(PrimitiveType::UInt16)),
            reserved(keyword::UINT32).value(Type::Primitive(PrimitiveType::UInt32)),
            reserved(keyword::UINT64).value(Type::Primitive(PrimitiveType::UInt64)),
        ))
        .context(StrContext::Label("uint type")),
        reserved(keyword::BOOL)
            .value(Type::Primitive(PrimitiveType::Bool))
            .context(StrContext::Label("bool type")),
        reserved(keyword::BYTE)
            .value(Type::Primitive(PrimitiveType::Byte))
            .context(StrContext::Label("byte type")),
        reserved(keyword::ADDRESS)
            .value(Type::Primitive(PrimitiveType::Address))
            .context(StrContext::Label("Address type")),
        // Fallback: any other identifier is a named struct type, resolved
        // against the `.fis` struct declarations during validation (#124).
        identifier
            .map(|name: &str| Type::Struct(name.to_string()))
            .context(StrContext::Label("struct type name")),
    ))
    .parse_next(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::lexer::new_input;

    fn ty(src: &str) -> Type {
        let mut input = new_input(src);
        parse(&mut input).expect("parse type")
    }

    #[test]
    fn parses_scalar_types() {
        assert_eq!(ty("uint32"), Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(ty("byte"), Type::Primitive(PrimitiveType::Byte));
        assert_eq!(ty("Packet"), Type::Struct("Packet".to_string()));
    }

    #[test]
    fn parses_fixed_size_array() {
        assert_eq!(
            ty("byte[16]"),
            Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Lit(16),
            }
        );
        assert_eq!(
            ty("byte[PACKET_BUFFER_SIZE]"),
            Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Named("PACKET_BUFFER_SIZE".to_string()),
            }
        );
    }
}
