use serde::Serialize;
use winnow::Parser;
use winnow::combinator::{alt, delimited, seq, todo};
use std::ops::Range;

use crate::parser::lexer::{ws, identifier};
use crate::parser::{PResult, parse_types};

/// Statements
/// 
use super::expr::{Expr, CExpr};
use super::types::Type;

pub enum Statement{
    /// Global variable declaration.
    ///
    /// Syntax: `TypeName varname (= expr);`
    Decl(VarDecl),
    Assign(Assign),
    Call(CExpr),
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VarDecl{
    /// The variable's type.
    pub type_name: Type,
    /// The variable's name.
    pub var_name: String,
    /// The optional initialiser.
    //initial: Option<Expr>,
    /// Error positioning.
    pub span: Range<usize>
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
                var_decl(full_input).map(Statement::Decl),
                assign(full_input).map(Statement::Assign),
                call(full_input).map(Statement::Call)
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
                _: ws,
                var_name: identifier,
                //initial: opt(parse_expr),
                _: (ws, ';'),
                span: "".value(0..0usize)
            }
        }.parse_next(input)?;
        let end = full_input.len() - input.len();
        decl.span = start..end;
        Ok(decl)
    }
}

fn assign<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Assign> + 'i {
    todo
}

fn call<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CExpr> + 'i {
    todo
}