//! Parser for Fiducia statements.
//!
//! Currently supports variable declarations (`Type varname ;`). Assignment
//! and call statements are scaffolded but not yet implemented.

use serde::Serialize;
use winnow::Parser;
use winnow::combinator::{alt, delimited, seq, todo};
use std::ops::Range;

use crate::parser::lexer::{ws, identifier};
use crate::parser::{PResult, parse_types};

use super::expr::{Expr, CExpr};
use super::types::Type;

/// A statement in the Fiducia language.
pub enum Statement{
    /// Global variable declaration.
    ///
    /// Syntax: `TypeName varname (= expr);`
    Decl(VarDecl),
    /// Assignment to an existing variable. Parser TBD.
    Assign(Assign),
    /// Function call as a statement. Parser TBD.
    Call(CExpr),
}

/// A variable declaration AST node.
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

/// Assignment AST node.
#[derive(Debug, Clone, PartialEq)]
pub struct Assign{
    /// The target variable's name.
    pub var_name: String,
    /// The right-hand side expression.
    pub rhs: Expr,
}

/// Parse a single statement.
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

/// Parse a variable declaration: `Type varname ;`.
pub fn var_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<VarDecl> + 'i {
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