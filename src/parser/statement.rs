use winnow::Parser;
use winnow::combinator::{delimited, alt, seq};
use winnow::error::{StrContext, StrContextValue};
use std::ops::Range;

use crate::parser::lexer::{ws, identifier};
use crate::parser::{PResult, parse_types};

/// Statements
/// 
use super::expr::{Expr, FnExpr};
use super::types::Type;

pub enum Statement{
    /// Global variable declaration.
    ///
    /// Syntax: `TypeName varname (= expr);`
    VarDecl(VarDecl),
    Assignment(Assign),
    Expr(Expr),
}

struct VarDecl{
    /// The variable's type.
    type_name: Type,
    /// The variable's name.
    var_name: String,
    /// The optional initialiser.
    initial: Option<Expr>,
    /// Error positioning.
    span: Range<usize>
}

struct Assign{
    var_name: String,
    rhs: Expr,
}

pub fn parse<'i>(full_input: &'i str)-> impl FnMut(&mut &'i str) -> PResult<Statement> + 'i {
    move|input: &mut &'i str| {
        delimited(
            ws,
            alt((
                var_decl(full_input).map(Statement::VarDecl),
                assignment(full_input),
                expr_stmt(full_input)
            )),
            ws,
        ).parse_next(input)
    }
}

fn var_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<VarDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            VarDecl{
                type_name: parse_types,
                var_name: identifier,
                initial: opt(parse_expr),
                span: "".value(0..0usize)
            }
        }.parse_next(input)?;
        let end = full_input.len() - input.len();
        decl.span = start..end;
        Ok(decl)
    }
}