//! Data-layer grammar (#69): struct and const declarations.
//!
//! These items are shared grammar fragments — the same surface appears at the
//! top level of both `.fis` files (system-wide data layer, [`super::system`])
//! and `.fi` files (program-local structs, #239, [`super::program`]), so the
//! parsers live here rather than in either file's module.

use winnow::combinator::{alt, cut_err, repeat, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use crate::ast::{ConstDecl, DataDecl, StructDecl, StructField};

use super::expr::parse as parse_expr;
use super::lexer::{identifier, keyword, reserved, spanned, ws, PResult};
use super::types::parse as parse_type;

/// Parse one struct field: `name ':' Type ';'`.
fn struct_field<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<StructField> + 'i {
    move |input: &mut &'i str| {
        let (mut field, span) = spanned(
            full_input,
            seq! {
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
            },
        )
        .parse_next(input)?;
        field.span = span;
        Ok(field)
    }
}

/// Parse a struct declaration: `'struct' Name '{' field* '}'`.
pub(crate) fn struct_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<StructDecl> + 'i {
    move |input: &mut &'i str| {
        let (mut decl, span) = spanned(
            full_input,
            seq! {
                StructDecl {
                    // The `struct` keyword disambiguates; everything after commits.
                    _: (ws, reserved(keyword::STRUCT), ws),
                    name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("struct name")),
                    _: cut_err((ws, '{'))
                        .context(StrContext::Expected(StrContextValue::CharLiteral('{'))),
                    fields: repeat(0.., struct_field(full_input)),
                    _: cut_err((ws, '}'))
                        .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
                    span: "".value(0..0usize),
                }
            },
        )
        .parse_next(input)?;
        decl.span = span;
        Ok(decl)
    }
}

/// Parse a constant declaration: `'const' NAME ':' Type '=' expr ';'`.
fn const_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ConstDecl> + 'i {
    move |input: &mut &'i str| {
        let (mut decl, span) = spanned(
            full_input,
            seq! {
                ConstDecl {
                    // The `const` keyword disambiguates; everything after commits.
                    _: (ws, reserved(keyword::CONST), ws),
                    name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("constant name")),
                    _: cut_err((ws, ':', ws))
                        .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
                    ty: cut_err(parse_type).context(StrContext::Label("constant type")),
                    _: cut_err((ws, '=', ws))
                        .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                    value: cut_err(parse_expr(full_input))
                        .context(StrContext::Label("constant value")),
                    _: cut_err((ws, ';'))
                        .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
                    span: "".value(0..0usize),
                }
            },
        )
        .parse_next(input)?;
        decl.span = span;
        Ok(decl)
    }
}

/// Parse one data-layer item (struct or const declaration).
pub(crate) fn data_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<DataDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            struct_decl(full_input).map(DataDecl::Struct),
            const_decl(full_input).map(DataDecl::Const),
        ))
        .parse_next(input)
    }
}
