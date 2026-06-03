//! Expression AST nodes for the Fiducia expression language.

use winnow::combinator::{alt, separated, seq, terminated};
use winnow::Parser;

use crate::parser::lexer::{bool_literal, identifier, ws};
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
    /// Variable reference (identifier). Used as call arguments until
    /// the full expression grammar (#105) lands.
    Var(String),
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

/// Logical/relational expression.
///
/// Currently only the two minimal forms `var` and `!var` are
/// supported — the rest of the logical grammar (conjunction, disjunction,
/// comparisons) is part of the wider expression task and is intentionally
/// deferred. Even so, the variable name is retained so downstream passes
/// can refer to the guarded variable; this is needed by the UPPAAL emit
/// to produce `var == true` / `var == false` guards.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum LExpr {
    /// `var` (`negated == false`) or `!var` (`negated == true`).
    Var {
        /// Identifier of the guarded variable.
        name: String,
        /// `true` when the use site was `[!var]`.
        negated: bool,
    },
}

/// Boolean expression.
///
/// Currently only the literals `true` and `false` are supported — the
/// rest of the boolean grammar (variables, conjunctions, comparisons)
/// is part of the wider expression task and is intentionally deferred.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum BExpr {
    /// Boolean literal: `true` or `false`.
    Lit(bool),
}

/// Function call expression: `alias '.' fn_name '(' args ')'`.
///
/// All callables are functions defined in imported C/Rust files, so the
/// alias is required — there are no local callables. Arguments are
/// parsed as comma-separated expressions.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CExpr {
    /// Module/import alias prefix (the `as` name from an `import` declaration).
    pub alias: String,
    /// Function name being called.
    pub fn_name: String,
    /// Argument expressions, in order.
    pub args: Vec<Expr>,
}

/// Parse a call expression: `alias '.' fn_name '(' args ')'`.
///
/// Arguments are comma-separated expressions. Full arithmetic/logical
/// arguments will be added once the expression grammar (#105) lands;
/// currently only boolean literals, calls, and variable references are
/// supported.
pub fn call_expr<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CExpr> + 'i {
    move |input: &mut &'i str| {
        seq!(CExpr {
            alias: terminated(identifier, '.'),
            fn_name: identifier,
            _: ('(', ws),
            args: separated(0.., parse(full_input), (ws, ',', ws)),
            _: (ws, ')'),
        })
        .parse_next(input)
    }
}

/// Parse a boolean expression. Currently the literals `true`/`false`.
pub fn bool_expr<'i>(input: &mut &'i str) -> PResult<BExpr> {
    bool_literal.map(BExpr::Lit).parse_next(input)
}

/// Parse an expression.
///
/// Dispatch order: call expression (requires `.` and `()`), boolean
/// literal, variable reference (bare identifier). Arithmetic and
/// logical expressions will be added once their grammars land (#105).
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Expr> + 'i {
    move |input: &mut &'i str| {
        alt((
            call_expr(full_input).map(Expr::Call),
            bool_expr.map(Expr::Bool),
            identifier.map(Expr::Var),
        ))
        .parse_next(input)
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
    fn test_call_expr_single_arg() {
        let input = "eth.handle_irq(eth)";
        let mut remaining = input;
        let cexpr = call_expr(input)(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "handle_irq");
        assert_eq!(cexpr.args, vec![Expr::Var("eth".to_string())]);
    }

    #[test]
    fn test_call_expr_multiple_args() {
        let input = "ethc.reply(req, len, resp)";
        let mut remaining = input;
        let cexpr = call_expr(input)(&mut remaining).unwrap();
        assert_eq!(cexpr.fn_name, "reply");
        assert_eq!(cexpr.args.len(), 3);
        assert_eq!(cexpr.args[0], Expr::Var("req".to_string()));
        assert_eq!(cexpr.args[1], Expr::Var("len".to_string()));
        assert_eq!(cexpr.args[2], Expr::Var("resp".to_string()));
    }

    #[test]
    fn test_call_expr_inside_parens_whitespace() {
        let input = "drv.start(   )";
        let mut remaining = input;
        let cexpr = call_expr(input)(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "drv");
        assert_eq!(cexpr.fn_name, "start");
        assert!(cexpr.args.is_empty());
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

    #[test]
    fn test_bool_expr_true() {
        let input = "true";
        let mut remaining = input;
        let bexpr = bool_expr(&mut remaining).unwrap();
        assert_eq!(bexpr, BExpr::Lit(true));
    }

    #[test]
    fn test_bool_expr_false() {
        let input = "false";
        let mut remaining = input;
        let bexpr = bool_expr(&mut remaining).unwrap();
        assert_eq!(bexpr, BExpr::Lit(false));
    }

    #[test]
    fn test_parse_dispatches_bool_literal() {
        let input = "true";
        let mut remaining = input;
        let expr = parse(input)(&mut remaining).unwrap();
        assert_eq!(expr, Expr::Bool(BExpr::Lit(true)));
    }

    #[test]
    fn test_parse_dispatches_call() {
        let input = "eth.send()";
        let mut remaining = input;
        let expr = parse(input)(&mut remaining).unwrap();
        match expr {
            Expr::Call(c) => {
                assert_eq!(c.alias, "eth");
                assert_eq!(c.fn_name, "send");
            }
            _ => panic!("expected Expr::Call"),
        }
    }

    #[test]
    fn test_parse_dispatches_var() {
        let input = "my_var";
        let mut remaining = input;
        let expr = parse(input)(&mut remaining).unwrap();
        assert_eq!(expr, Expr::Var("my_var".to_string()));
    }
}
