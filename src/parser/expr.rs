//! Expression AST nodes for the Fiducia expression language.

use crate::parser::PResult;
use winnow::combinator::{todo};

/// A Fiducia expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Arithmetic expression (integer-valued).
    Arith(AExpr),
    /// Logical/relational expression (boolean-valued).
    Logic(LExpr),
    /// Boolean expression.
    Bool(BExpr),
    /// Function calls.
    Call(CExpr),
}

// ============================================================================
// Parser stubs (to be implemented)
// ============================================================================

// TODO: implement `pub fn expr(input: &mut &str) -> PResult<Expr>`
// TODO: implement `pub fn aexpr(input: &mut &str) -> PResult<AExpr>`
// TODO: implement `pub fn lexpr(input: &mut &str) -> PResult<LExpr>`
// TODO: implement `pub fn bexpr(input: &mut &str) -> PResult<BExpr>`

// TODO: define AExpr
#[derive(Debug, Clone, PartialEq)]
pub struct AExpr; // using struct to make rustc happy, replace with enum when ready
                  /* pub enum AExpr{
                      /// Integer literal, example `42`
                      /// Varibale, example `x`
                      /// negation, example `-x`
                      /// binary operation, example `x + 1`
                  } */

// TODO: define LExpr
#[derive(Debug, Clone, PartialEq)]
pub struct LExpr;

// TODO: define BExpr
#[derive(Debug, Clone, PartialEq)]
pub struct BExpr;

#[derive(Debug, Clone, PartialEq)]
pub struct CExpr{
    pub alias: Option<String>,
    pub fn_name: String,
    pub args: Vec<Expr>
}

pub fn parse<'i>(full_input: &'i str) -> impl FnMut (&mut &'i str) -> PResult<Expr> + 'i {
    todo
}
