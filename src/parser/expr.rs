//! Expression AST nodes for the Fiducia expression language.

use winnow::combinator::{seq, terminated};
use winnow::Parser;

use crate::parser::lexer::{identifier, ws};
use crate::parser::PResult;

/// A Fiducia expression.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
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
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AExpr; // using struct to make rustc happy, replace with enum when ready
                  /* pub enum AExpr{
                      /// Integer literal, example `42`
                      /// Varibale, example `x`
                      /// negation, example `-x`
                      /// binary operation, example `x + 1`
                  } */

/// Logical/relational expression. Placeholder until the grammar lands.
// TODO: define LExpr
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LExpr;

/// Boolean expression. Placeholder until the grammar lands.
// TODO: define BExpr
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BExpr;

/// Function call expression: `alias '.' fn_name '(' args ')'`.
///
/// All callables are functions defined in imported C/Rust files, so the
/// alias is required — there are no local callables. Argument parsing is
/// deferred until the rest of the expression grammar lands.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CExpr {
    /// Module/import alias prefix (the `as` name from an `import` declaration).
    pub alias: String,
    /// Function name being called.
    pub fn_name: String,
    /// Argument expressions, in order. Currently always empty.
    pub args: Vec<Expr>,
}

/// Parse a call expression: `alias '.' fn_name '(' ')'`.
///
/// Argument parsing is deferred; `args` is currently always empty.
pub fn call_expr<'i>(_full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CExpr> + 'i {
    move |input: &mut &'i str| {
        seq!(CExpr {
            alias: terminated(identifier, '.'),
            fn_name: identifier,
            _: ('(', ws, ')'),
            args: "".value(Vec::new()),
        })
        .parse_next(input)
    }
}

/// Parse an expression.
///
/// Currently only call expressions are supported. Arithmetic, logical,
/// and boolean expressions will be added once their grammars land; until
/// then this is effectively `call_expr` lifted into `Expr::Call`.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Expr> + 'i {
    move |input: &mut &'i str| {
        // TODO: extend with AExpr / LExpr / BExpr alternatives.
        call_expr(full_input).map(Expr::Call).parse_next(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_call_expr_basic() {
        let input = "eth.send_packet()";
        let mut remaining = input;
        let cexpr = call_expr(input)(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "send_packet");
        assert!(cexpr.args.is_empty());
        assert_eq!(remaining, "");
    }

    #[test]
    fn test_call_expr_inside_parens_whitespace() {
        let input = "drv.start(   )";
        let mut remaining = input;
        let cexpr = call_expr(input)(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "drv");
        assert_eq!(cexpr.fn_name, "start");
    }

    #[test]
    fn test_call_expr_rejects_ws_around_dot() {
        let input = "drv . start()";
        let mut remaining = input;
        assert!(call_expr(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_call_expr_rejects_ws_before_paren() {
        let input = "drv.start ()";
        let mut remaining = input;
        assert!(call_expr(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_call_expr_requires_alias() {
        let input = "send_packet()";
        let mut remaining = input;
        assert!(call_expr(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_call_expr_requires_parens() {
        let input = "eth.send_packet";
        let mut remaining = input;
        assert!(call_expr(input)(&mut remaining).is_err());
    }
}
