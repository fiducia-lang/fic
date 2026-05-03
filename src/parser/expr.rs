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

/// Arithmetic (integer-valued) expression. Placeholder until the grammar lands.
// TODO: define AExpr
#[derive(Debug, Clone, PartialEq)]
pub struct AExpr; // using struct to make rustc happy, replace with enum when ready
                  /* pub enum AExpr{
                      /// Integer literal, example `42`
                      /// Varibale, example `x`
                      /// negation, example `-x`
                      /// binary operation, example `x + 1`
                  } */

/// Logical/relational expression. Placeholder until the grammar lands.
// TODO: define LExpr
#[derive(Debug, Clone, PartialEq)]
pub struct LExpr;

/// Boolean expression. Placeholder until the grammar lands.
// TODO: define BExpr
#[derive(Debug, Clone, PartialEq)]
pub struct BExpr;

/// Function call expression: `(alias.)? fn_name(args)`.
#[derive(Debug, Clone, PartialEq)]
pub struct CExpr{
    /// Optional module/import alias prefix.
    pub alias: Option<String>,
    /// Function name being called.
    pub fn_name: String,
    /// Argument expressions, in order.
    pub args: Vec<Expr>
}

/// Parse an expression. Currently a placeholder — panics if invoked.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut (&mut &'i str) -> PResult<Expr> + 'i {
    todo
}
