//! Expression AST nodes for the Fiducia expression language.

use std::str;

/// A Fiducia expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Arithmetic expression (integer-valued).
    Arith(AExpr),
    /// Logical/relational expression (boolean-valued).
    Logic(LExpr),
    /// Boolean expression.
    Bool(BExpr),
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
