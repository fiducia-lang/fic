//! Parser for `.fis` data-layer items: struct types and constants (#69).
//!
//! The data layer is the system-wide vocabulary shared by every PD and by
//! the C/Rust implementations: payload struct types (referenced by typed
//! channel buffers, #122) and layout constants. Items are flat, C-like,
//! top-level declarations in the `.fis` file:
//!
//! ```text
//! struct Packet {
//!     id: uint32;
//!     length: uint16;
//!     payload: uint8;
//! }
//!
//! const RBD_COUNT: int = 64;
//! const RING_BYTES: int = RBD_COUNT * sizeof(Packet);
//! ```
//!
//! Const right-hand sides parse as full [`Expr`]; evaluation is restricted
//! to the const-folding subset during validation (`pass/data.rs`):
//! literals, references to other consts, `sizeof(T)`, and unary/binary
//! arithmetic — calls and runtime variables are rejected in const position.

use std::ops::Range;

use serde::Serialize;
use winnow::combinator::{alt, cut_err, repeat, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use super::expr::{parse as parse_expr, Expr};
use super::lexer::{identifier, keyword, reserved, ws, PResult};
use super::types::{parse as parse_type, Type};

// ============================================================================
// AST
// ============================================================================

/// One field of a struct declaration: `name: Type;`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StructField {
    /// Field name.
    pub name: String,
    /// Field type — a primitive or another declared struct (no recursion).
    pub ty: Type,
    /// Byte span of the field in the source.
    pub span: Range<usize>,
}

/// A struct type declaration: `struct Name { field: Type; ... }`.
///
/// Struct names use `UpperCamelCase` by convention. Fields are flat — no
/// collection types, no pointers (#107); a field may be another declared
/// struct, but recursion (direct or indirect) is rejected so `sizeof` is
/// always computable at compile time.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StructDecl {
    /// Type name.
    pub name: String,
    /// Fields, in declaration (and layout) order.
    pub fields: Vec<StructField>,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}

/// A constant declaration: `const NAME: Type = expr;`.
///
/// `NAME` uses `SCREAMING_SNAKE_CASE` by convention. The value is folded
/// at compile time; it may reference previously declared constants and
/// `sizeof` of declared types.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConstDecl {
    /// Constant name.
    pub name: String,
    /// Declared type.
    pub ty: Type,
    /// Right-hand side expression (const-folding subset).
    pub value: Expr,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}

/// A data-layer item — dispatch type for the `.fis` top-level parser.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum DataDecl {
    /// `struct Name { ... }`
    Struct(StructDecl),
    /// `const NAME: Type = expr;`
    Const(ConstDecl),
}

// ============================================================================
// Parsers
// ============================================================================

/// Parse one struct field: `name ':' Type ';'`.
fn struct_field<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<StructField> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut field = seq! {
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
        .parse_next(input)?;
        field.span = start..(full_input.len() - input.len());
        Ok(field)
    }
}

/// Parse a struct declaration: `'struct' Name '{' field* '}'`.
fn struct_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<StructDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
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
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse a constant declaration: `'const' NAME ':' Type '=' expr ';'`.
fn const_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ConstDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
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
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse one data-layer item (struct or const declaration).
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<DataDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            struct_decl(full_input).map(DataDecl::Struct),
            const_decl(full_input).map(DataDecl::Const),
        ))
        .parse_next(input)
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::PrimitiveType;

    fn parse_one(input: &str) -> DataDecl {
        let mut remaining = input;
        parse(input)(&mut remaining).unwrap()
    }

    #[test]
    fn test_struct_basic() {
        let DataDecl::Struct(s) =
            parse_one("struct Packet {\n    id: uint32;\n    length: uint16;\n}")
        else {
            panic!("expected struct")
        };
        assert_eq!(s.name, "Packet");
        assert_eq!(s.fields.len(), 2);
        assert_eq!(s.fields[0].name, "id");
        assert_eq!(s.fields[0].ty, Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(s.fields[1].name, "length");
    }

    #[test]
    fn test_struct_empty() {
        let DataDecl::Struct(s) = parse_one("struct Unit {}") else {
            panic!("expected struct")
        };
        assert!(s.fields.is_empty());
    }

    #[test]
    fn test_struct_nested_field_type() {
        let DataDecl::Struct(s) = parse_one("struct Header { packet: Packet; flags: uint8; }")
        else {
            panic!("expected struct")
        };
        assert_eq!(s.fields[0].ty, Type::Struct("Packet".to_string()));
    }

    #[test]
    fn test_struct_missing_semicolon_rejected() {
        let input = "struct P { id: uint32 }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_const_literal() {
        let DataDecl::Const(c) = parse_one("const RBD_COUNT: int = 64;") else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RBD_COUNT");
        assert_eq!(c.ty, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_const_expression_rhs() {
        // Full Expr grammar in const position: folding happens in the pass.
        let DataDecl::Const(c) = parse_one("const RING_BYTES: int = RBD_COUNT * sizeof(Packet);")
        else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RING_BYTES");
        assert!(matches!(c.value, Expr::Binary { .. }));
    }

    #[test]
    fn test_const_missing_type_rejected() {
        let input = "const N = 4;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_struct_span_bounds() {
        let src = "struct P { id: uint32; }";
        let DataDecl::Struct(s) = parse_one(src) else {
            panic!()
        };
        assert_eq!(&src[s.span.clone()], src);
    }
}
