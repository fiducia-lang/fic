//! Data-layer grammar: the `.fis`'s struct and const declarations, items
//! of [`super::system`].

use winnow::combinator::{alt, cut_err, delimited, opt, peek, preceded, repeat, separated, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use crate::ast::{ConstDecl, DataDecl, StructDecl, StructField};

use super::expr::parse as parse_expr;
use super::lexer::{identifier, keyword, reserved, ws, Input, PResult};
use super::types::parse as parse_type;

/// Parse one struct field: `name ':' Type ';'`.
fn struct_field(input: &mut Input<'_>) -> PResult<StructField> {
    let (mut field, span) = seq! {
        StructField {
            _: ws,
            name: identifier.map(str::to_string),
            _: cut_err((ws, ':', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
            ty: cut_err(parse_type).context(StrContext::Label("field type")),
            _: cut_err((ws, ';'))
                .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    field.span = span;
    Ok(field)
}

/// Parse a struct annotation, `@attr(packed)`: one or more attributes,
/// `packed` the only one, then a `struct` must follow.
fn attr(input: &mut Input<'_>) -> PResult<()> {
    preceded(
        (ws, "@attr", ws),
        // Commit once the `@attr` keyword is seen.
        cut_err(delimited(
            ('(', ws),
            separated(
                1..,
                identifier.verify(|a: &str| a == "packed"),
                (ws, ',', ws),
            ),
            (ws, ')'),
        ))
        .map(|_: Vec<&str>| ())
        .context(StrContext::Expected(StrContextValue::Description(
            "@attr(packed)",
        ))),
    )
    .parse_next(input)?;
    cut_err(peek((ws, reserved(keyword::STRUCT))))
        .context(StrContext::Expected(StrContextValue::Description(
            "`struct` declaration after the @attr annotation",
        )))
        .parse_next(input)
        .map(|_| ())
}

/// Parse a struct declaration: `attr? 'struct' Name '{' field* '}'`.
fn struct_decl(input: &mut Input<'_>) -> PResult<StructDecl> {
    let (mut decl, span) = seq! {
        StructDecl {
            packed: opt(attr).map(|a| a.is_some()),
            // The `struct` keyword disambiguates; everything after commits.
            _: (ws, reserved(keyword::STRUCT), ws),
            name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("struct name")),
            _: cut_err((ws, '{'))
                .context(StrContext::Expected(StrContextValue::CharLiteral('{'))),
            fields: repeat(0.., struct_field),
            _: cut_err((ws, '}'))
                .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

/// Parse a constant declaration: `'const' NAME ':' Type '=' expr ';'`.
fn const_decl(input: &mut Input<'_>) -> PResult<ConstDecl> {
    let (mut decl, span) = seq! {
        ConstDecl {
            // The `const` keyword disambiguates; everything after commits.
            _: (ws, reserved(keyword::CONST), ws),
            name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("constant name")),
            _: cut_err((ws, ':', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
            ty: cut_err(parse_type).context(StrContext::Label("constant type")),
            _: cut_err((ws, '=', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
            value: cut_err(parse_expr)
                .context(StrContext::Label("constant value")),
            _: cut_err((ws, ';'))
                .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

/// Parse one data-layer item (struct or const declaration).
pub(crate) fn data_decl(input: &mut Input<'_>) -> PResult<DataDecl> {
    alt((
        struct_decl.map(DataDecl::Struct),
        const_decl.map(DataDecl::Const),
    ))
    .parse_next(input)
}
