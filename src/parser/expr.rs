//! Expression AST nodes and parser for the Fiducia expression language.
//!
//! # Grammar
//!
//! ```text
//! e   ::= v                       -- literal
//!       | x                       -- variable reference
//!       | alias.fn(args)          -- function call
//!       | sizeof(T)               -- size of type T
//!       | uop e                   -- unary
//!       | e binop e               -- binary
//!
//!       | e.field                 -- field access (base restricted to
//!                                    a variable, call, or field chain)
//!
//! v   ::= int_lit                 -- decimal integer, e.g. 42
//!       | hex_lit                 -- hex integer, e.g. 0xFF
//!       | bool_lit                -- true | false
//!
//! uop   ::= - | ! | ~
//! binop ::= + | - | * | / | %
//!         | == | != | < | <= | > | >=
//!         | && | ||
//!         | & | | | ^ | << | >>
//! ```
//!
//! # Operator precedence (loosest → tightest)
//!
//! | Level | Operators              |
//! |-------|------------------------|
//! | 1     | `\|\|`                 |
//! | 2     | `&&`                   |
//! | 3     | `\|`                   |
//! | 4     | `^`                    |
//! | 5     | `&`                    |
//! | 6     | `==`, `!=`             |
//! | 7     | `<`, `<=`, `>`, `>=`   |
//! | 8     | `<<`, `>>`             |
//! | 9     | `+`, `-`               |
//! | 10    | `*`, `/`, `%`          |
//! | 11    | unary `-`, `!`, `~`    |
//! | 12    | primary atoms          |

use std::ops::Range;

use winnow::combinator::{
    alt, cut_err, delimited, expression, fail, not, peek, preceded, repeat, separated, seq,
    terminated, Infix, Postfix,
};
use winnow::error::{ContextError, ErrMode, StrContext, StrContextValue};
use winnow::Parser;

use winnow::ascii::dec_uint;

use crate::ast::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
use crate::parser::lexer::{bool_literal, guard_depth, hex, identifier, reserved, ws, Input};
use crate::parser::types::parse as parse_type;
use crate::parser::PResult;

// ============================================================================
// Parsers
// ============================================================================

/// Parse a call expression: `alias '.' fn_name '(' args ')'`.
///
/// Arguments are comma-separated full expressions.
pub fn call_expr(input: &mut Input<'_>) -> PResult<CExpr> {
    seq!(CExpr {
        alias: terminated(identifier.map(str::to_string), '.'),
        fn_name: identifier.map(str::to_string),
        _: ('(', ws),
        args: separated(0.., parse, (ws, ',', ws)),
        _: (ws, ')'),
    })
    .parse_next(input)
}

/// Parse a `sizeof(T)` expression.
fn sizeof_expr(input: &mut Input<'_>) -> PResult<ExprKind> {
    preceded(
        (reserved("sizeof"), ws, '(', ws),
        terminated(parse_type.map(ExprKind::Sizeof), (ws, ')')),
    )
    .parse_next(input)
}

/// Parse a literal: hex (tried first, so `0x...` isn't mis-parsed as `0`),
/// then unsigned decimal, then bool.
///
/// Literals are always unsigned — `-` is never part of a literal token,
/// only the unary `Neg` operator (so `-128` parses as `Neg(128)`, not a
/// negative `Lit`).
fn literal(input: &mut Input<'_>) -> PResult<ExprKind> {
    alt((
        hex.map(|v| ExprKind::Lit(Lit::Hex(v))),
        dec_uint::<_, u64, _>
            .try_map(i64::try_from)
            .map(|v| ExprKind::Lit(Lit::Int(v))),
        bool_literal.map(|b| ExprKind::Lit(Lit::Bool(b))),
    ))
    .parse_next(input)
}

/// Parse an operand — the bottom slot of [`expression`]'s Pratt parser.
///
/// This is the sole re-entry point for expression nesting — both the
/// grouping-parens branch (`(e)`) and `call_expr`'s arguments (each a full
/// `parse`, which climbs back down to `operand`) recurse through here, so
/// it's the one place [`guard_depth`] needs wrapping around: an
/// adversarial `((((((...))))))`, or `f(f(f(f(...))))`, would otherwise
/// grow the Rust call stack without bound. `expression`'s own recursion
/// for a binary operator's right-hand side is separate and unguarded on
/// purpose — it's bounded by the grammar's fixed ~10 precedence levels,
/// not by input length.
fn operand(input: &mut Input<'_>) -> PResult<Expr> {
    // 64, not the 128 the hand-written pratt allowed: `expression`'s
    // internal recursion (expression_impl) costs more stack per nesting
    // level. Measured in a debug build's default test-thread stack: the
    // heaviest chain (nested call arguments: operand -> call_expr ->
    // parse -> expression -> operand) is safe at 100 levels and
    // overflows at 128; nested parens are safe at 128 and overflow at
    // 200. 64 leaves a comfortable margin under the 100-level safe
    // point, matching guard_depth's per-chokepoint tuning.
    guard_depth(operand_inner, 64).parse_next(input)
}

/// Call must be tried before bare identifier — both start with an
/// identifier token. Grouping `(e)` re-enters the precedence climb and
/// yields the inner expression with no AST node of its own, e.g. for
/// `(eir & (1 << 25)) != 0` where C precedence works against intent.
fn operand_inner(input: &mut Input<'_>) -> PResult<Expr> {
    alt((
        delimited(('(', ws), parse, (ws, ')')).map(|e| e.kind),
        sizeof_expr,
        call_expr.map(ExprKind::Call),
        unary_expr,
        literal,
        identifier.map(|s| ExprKind::Var(s.to_string())),
    ))
    .with_span()
    .map(|(kind, span)| Expr { kind, span })
    .parse_next(input)
}

/// Parse a unary expression: (`-` | `!` | `~`)+ operand.
///
/// Flattened rather than recursive (`repeat` collecting a flat `Vec`, then
/// a plain loop folding it into the nested `Unary` tree) instead of
/// `unary_expr` parsing one operator and recursing into `operand` for the
/// rest: a chain of unary operators is really a flat list in disguise, and
/// an adversarial `-----------------x` shouldn't cost one Rust stack frame
/// per `-`. This is also why [`expression`]'s `.prefix()` slot is left
/// unused: winnow recurses once per prefix operator with no depth guard
/// (re-opening the #297 denial of service), and a prefix fold cannot recover the
/// operator's start offset for exact spans. Reproduces the same spans the
/// recursive version gave: each nested level's span used to come from its
/// own independent `operand` call re-entering `.with_span()`; here each
/// op's own span (captured during the `repeat`) supplies the start, and
/// the parsed base's span end is shared by every level, which is the same
/// pairing.
fn unary_expr(input: &mut Input<'_>) -> PResult<ExprKind> {
    let ops: Vec<(UnaryOp, Range<usize>)> = repeat(
        1..,
        terminated(
            alt((
                '-'.value(UnaryOp::Neg),
                '!'.value(UnaryOp::Not),
                '~'.value(UnaryOp::BitNot),
            ))
            .with_span(),
            ws,
        ),
    )
    .parse_next(input)?;

    let mut acc = operand.parse_next(input)?;
    for (op, op_span) in ops.into_iter().rev() {
        acc = Expr {
            span: op_span.start..acc.span.end,
            kind: ExprKind::Unary {
                op,
                operand: Box::new(acc),
            },
        };
    }
    Ok(acc.kind)
}

/// The infix-operator slot of [`expression`]'s Pratt parser.
///
/// Item type of the operator table: winnow's [`Infix`], carrying the
/// operator's binding power and fold function.
type InfixOp<'i> = Infix<Input<'i>, Expr, ErrMode<ContextError>>;

/// Build a `Binary` node spanning both operands — the fold shared by
/// every infix operator in [`infix_op`]'s table.
fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr {
        span: lhs.span.start..rhs.span.end,
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
    }
}

/// Try to parse an infix binary operator, yielding its table entry.
///
/// Two-character tokens are tried before their single-character prefixes to
/// avoid partial matches (e.g. `<<` before `<`, `&&` before `&`). All
/// operators are left-associative; binding powers come from
/// [`BinaryOp::prec`], the single source of truth. Surrounding whitespace
/// belongs to the operator: winnow's checkpoint/reset around this parser
/// guarantees trailing whitespace stays unconsumed when no operator
/// follows.
fn infix_op<'i>(input: &mut Input<'i>) -> PResult<InfixOp<'i>> {
    use Infix::Left;
    // `$op` must be a path to a unit variant so the fold closure stays
    // non-capturing (winnow's folds are plain `fn` pointers).
    macro_rules! left {
        ($op:path) => {
            Left(i64::from($op.prec()), |_: &mut _, lhs, rhs| {
                Ok(binary($op, lhs, rhs))
            })
        };
    }
    delimited(
        ws,
        alt((
            alt((
                "<<".value(left!(BinaryOp::Shl)),
                ">>".value(left!(BinaryOp::Shr)),
                "<=".value(left!(BinaryOp::Le)),
                ">=".value(left!(BinaryOp::Ge)),
                "==".value(left!(BinaryOp::Eq)),
                "!=".value(left!(BinaryOp::Ne)),
                "&&".value(left!(BinaryOp::And)),
                "||".value(left!(BinaryOp::Or)),
            )),
            alt((
                alt((
                    '+'.value(left!(BinaryOp::Add)),
                    // `-` must not consume the `->` process arrow.
                    terminated('-', not(peek('>'))).value(left!(BinaryOp::Sub)),
                    '*'.value(left!(BinaryOp::Mul)),
                    '/'.value(left!(BinaryOp::Div)),
                    '%'.value(left!(BinaryOp::Mod)),
                )),
                alt((
                    '<'.value(left!(BinaryOp::Lt)),
                    '>'.value(left!(BinaryOp::Gt)),
                    '&'.value(left!(BinaryOp::BitAnd)),
                    '|'.value(left!(BinaryOp::BitOr)),
                    '^'.value(left!(BinaryOp::BitXor)),
                )),
            )),
        )),
        ws,
    )
    .parse_next(input)
}

/// Whether `e` can be the base of a `.field` access.
///
/// Checked structurally at parse time, without a type environment —
/// mirrors `is_boolean_shaped` in `process.rs`, which rejects shapes for
/// guards the same way.
fn is_fieldable(e: &ExprKind) -> bool {
    matches!(
        e,
        ExprKind::Var(_) | ExprKind::Call(_) | ExprKind::Field { .. }
    )
}

/// Static diagnostic text for a `.field` applied to a non-fieldable base.
///
/// `StrContextValue::Description` only accepts `&'static str`, so the
/// message is chosen by shape rather than built dynamically.
fn field_base_error_msg(e: &ExprKind) -> &'static str {
    match e {
        ExprKind::Lit(_) => "field access requires a variable or call on the left, found a literal",
        ExprKind::Sizeof(_) => {
            "field access requires a variable or call on the left, found `sizeof(...)`"
        }
        ExprKind::Unary { .. } => {
            "field access requires a variable or call on the left, found a unary expression"
        }
        ExprKind::Binary { .. } => {
            "field access requires a variable or call on the left, found a binary expression"
        }
        ExprKind::Var(_) | ExprKind::Call(_) | ExprKind::Field { .. } => {
            unreachable!("is_fieldable bases never reach field_base_error_msg")
        }
    }
}

/// Binding power of postfix field access — above every [`BinaryOp::prec`]
/// level (max 10), so `.field` binds tighter than any binary operator:
/// `a + b.c` is `a + (b.c)`.
const FIELD_PREC: i64 = 20;

/// The postfix slot of [`expression`]'s Pratt parser: field access.
///
/// Matches `'.'` only when an identifier follows (the `peek` keeps a bare
/// trailing `.` backtrackable, leaving it unconsumed for the caller —
/// same as the old loop's whole-postfix `opt`). The field name itself is
/// parsed by [`field_fold`].
fn field_access<'i>(
    input: &mut Input<'i>,
) -> PResult<Postfix<Input<'i>, Expr, ErrMode<ContextError>>> {
    (ws, '.', ws, peek(identifier))
        .value(Postfix(FIELD_PREC, field_fold))
        .parse_next(input)
}

/// Fold for [`field_access`]: parse the field name, gate the base on
/// [`is_fieldable`], and build the `Field` node spanning base-to-field.
fn field_fold(input: &mut Input<'_>, base: Expr) -> PResult<Expr> {
    let (field, field_span) = identifier.with_span().parse_next(input)?;
    if !is_fieldable(&base.kind) {
        return cut_err(fail::<_, Expr, _>)
            .context(StrContext::Label("field access"))
            .context(StrContext::Expected(StrContextValue::Description(
                field_base_error_msg(&base.kind),
            )))
            .parse_next(input);
    }
    let start = base.span.start;
    Ok(Expr {
        kind: ExprKind::Field {
            expr: Box::new(base),
            field: field.to_string(),
        },
        span: start..field_span.end,
    })
}

/// Parse a full expression.
///
/// Entry point for the Fiducia expression language, built on winnow's
/// [`expression`] Pratt combinator: [`operand`] fills the bottom slot,
/// [`field_access`] the postfix slot, [`infix_op`] the infix slot. The
/// `.prefix()` slot is deliberately unused — see [`unary_expr`]. The
/// returned `Expr` carries its own span, as does every nested
/// sub-expression.
pub fn parse(input: &mut Input<'_>) -> PResult<Expr> {
    expression(operand)
        .postfix(field_access)
        .infix(infix_op)
        .parse_next(input)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{PrimitiveType, Type};
    use crate::parser::lexer::new_input;
    use winnow::stream::Location;

    #[test]
    fn test_grouping_parens() {
        // Parens override precedence and add no AST node.
        let e = parse_expr("(a + b) * c");
        let ExprKind::Binary {
            op: BinaryOp::Mul,
            lhs,
            ..
        } = e.kind
        else {
            panic!("expected Mul at top")
        };
        assert!(matches!(
            lhs.kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));

        // The C-precedence bitmask idiom is now writable.
        let e = parse_expr("(eir & (1 << 25)) != 0");
        assert!(matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::Ne,
                ..
            }
        ));

        // Nested + redundant parens collapse to the inner expression.
        let e = parse_expr("((x))");
        assert!(matches!(e.kind, ExprKind::Var(ref n) if n == "x"));
    }

    #[test]
    fn test_unclosed_paren_rejected() {
        let mut remaining = new_input("(a + b");
        assert!(parse(&mut remaining).is_err());
    }

    fn parse_expr(src: &str) -> Expr {
        let mut remaining = new_input(src);
        parse(&mut remaining).expect("parse failed")
    }

    // --- Literals ---

    #[test]
    fn test_int_literal_decimal() {
        assert!(matches!(parse_expr("42").kind, ExprKind::Lit(Lit::Int(42))));
    }

    #[test]
    fn test_int_literal_zero() {
        assert!(matches!(parse_expr("0").kind, ExprKind::Lit(Lit::Int(0))));
    }

    #[test]
    fn test_hex_literal() {
        assert!(matches!(
            parse_expr("0xFF").kind,
            ExprKind::Lit(Lit::Hex(255))
        ));
    }

    #[test]
    fn test_hex_literal_with_underscores() {
        assert!(matches!(
            parse_expr("0x3_000_000").kind,
            ExprKind::Lit(Lit::Hex(0x3_000_000))
        ));
    }

    #[test]
    fn test_bool_literal_true() {
        assert!(matches!(
            parse_expr("true").kind,
            ExprKind::Lit(Lit::Bool(true))
        ));
    }

    #[test]
    fn test_bool_literal_false() {
        assert!(matches!(
            parse_expr("false").kind,
            ExprKind::Lit(Lit::Bool(false))
        ));
    }

    // --- Variable ---

    #[test]
    fn test_var() {
        assert!(matches!(parse_expr("my_var").kind, ExprKind::Var(ref n) if n == "my_var"));
    }

    // --- sizeof ---

    #[test]
    fn test_sizeof_int() {
        assert!(matches!(
            parse_expr("sizeof(int)").kind,
            ExprKind::Sizeof(Type::Primitive(PrimitiveType::Int))
        ));
    }

    #[test]
    fn test_sizeof_uint32() {
        assert!(matches!(
            parse_expr("sizeof(uint32)").kind,
            ExprKind::Sizeof(Type::Primitive(PrimitiveType::UInt32))
        ));
    }

    // --- Unary ---

    #[test]
    fn test_unary_neg() {
        let e = parse_expr("-x");
        assert!(matches!(
            e.kind,
            ExprKind::Unary {
                op: UnaryOp::Neg,
                ..
            }
        ));
    }

    #[test]
    fn test_unary_not() {
        let e = parse_expr("!flag");
        assert!(matches!(
            e.kind,
            ExprKind::Unary {
                op: UnaryOp::Not,
                ..
            }
        ));
    }

    #[test]
    fn test_unary_bitnot() {
        let e = parse_expr("~mask");
        assert!(matches!(
            e.kind,
            ExprKind::Unary {
                op: UnaryOp::BitNot,
                ..
            }
        ));
    }

    #[test]
    fn test_unary_chain_spans() {
        // "--x": flattened parsing must reproduce the same nested shape
        // and per-level spans the old recursive version gave — outer
        // Unary spans the whole "--x", inner Unary spans "-x", and the
        // innermost operand spans just "x".
        let e = parse_expr("--x");
        assert_eq!(e.span, 0..3);
        match e.kind {
            ExprKind::Unary {
                op: UnaryOp::Neg,
                operand,
            } => {
                assert_eq!(operand.span, 1..3);
                match operand.kind {
                    ExprKind::Unary {
                        op: UnaryOp::Neg,
                        operand: inner,
                    } => {
                        assert_eq!(inner.span, 2..3);
                        assert!(matches!(inner.kind, ExprKind::Var(ref n) if n == "x"));
                    }
                    other => panic!("expected inner Unary, got {other:?}"),
                }
            }
            other => panic!("expected outer Unary, got {other:?}"),
        }
    }

    // --- Binary arithmetic ---

    #[test]
    fn test_binary_add() {
        let e = parse_expr("a + 1");
        match e.kind {
            ExprKind::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert!(matches!(lhs.kind, ExprKind::Var(ref n) if n == "a"));
                assert!(matches!(rhs.kind, ExprKind::Lit(Lit::Int(1))));
            }
            other => panic!("expected Add, got {other:?}"),
        }
    }

    #[test]
    fn test_binary_sub() {
        let e = parse_expr("x - 2");
        assert!(matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::Sub,
                ..
            }
        ));
    }

    #[test]
    fn test_binary_mul() {
        let e = parse_expr("n * 4");
        assert!(matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::Mul,
                ..
            }
        ));
    }

    // --- Precedence ---

    #[test]
    fn test_precedence_add_mul() {
        // a + b * c  →  Add(a, Mul(b, c))
        let e = parse_expr("a + b * c");
        match e.kind {
            ExprKind::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert!(matches!(lhs.kind, ExprKind::Var(ref n) if n == "a"));
                assert!(matches!(
                    rhs.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
            }
            other => panic!("expected Add at root, got {other:?}"),
        }
    }

    #[test]
    fn test_precedence_mul_add() {
        // a * b + c  →  Add(Mul(a, b), c)
        let e = parse_expr("a * b + c");
        match e.kind {
            ExprKind::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    lhs.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
                assert!(matches!(rhs.kind, ExprKind::Var(ref n) if n == "c"));
            }
            other => panic!("expected Add at root, got {other:?}"),
        }
    }

    #[test]
    fn test_precedence_comparison_over_logical() {
        // a < b && c > d  →  And(Lt(a,b), Gt(c,d))
        let e = parse_expr("a < b && c > d");
        assert!(matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::And,
                ..
            }
        ));
    }

    // --- Comparison ---

    #[test]
    fn test_chained_comparison_left_associative() {
        // a == b == c → Eq(Eq(a, b), c): every operator row in infix_op's
        // table is Infix::Left. Pins the choice of Left over
        // Infix::Neither (which would reject chained comparisons the way
        // rustc does) — switching is a language decision, not a refactor.
        let e = parse_expr("a == b == c");
        match e.kind {
            ExprKind::Binary {
                op: BinaryOp::Eq,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    lhs.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Eq,
                        ..
                    }
                ));
                assert!(matches!(rhs.kind, ExprKind::Var(ref n) if n == "c"));
            }
            other => panic!("expected Eq at root, got {other:?}"),
        }
    }

    #[test]
    fn test_eq() {
        assert!(matches!(
            parse_expr("x == 0").kind,
            ExprKind::Binary {
                op: BinaryOp::Eq,
                ..
            }
        ));
    }

    #[test]
    fn test_lt() {
        assert!(matches!(
            parse_expr("n < 10").kind,
            ExprKind::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
    }

    #[test]
    fn test_le() {
        assert!(matches!(
            parse_expr("n <= 10").kind,
            ExprKind::Binary {
                op: BinaryOp::Le,
                ..
            }
        ));
    }

    // --- Logical ---

    #[test]
    fn test_logical_and() {
        assert!(matches!(
            parse_expr("a && b").kind,
            ExprKind::Binary {
                op: BinaryOp::And,
                ..
            }
        ));
    }

    #[test]
    fn test_logical_or() {
        assert!(matches!(
            parse_expr("x || y").kind,
            ExprKind::Binary {
                op: BinaryOp::Or,
                ..
            }
        ));
    }

    // --- Bitwise ---

    #[test]
    fn test_bitwise_and() {
        assert!(matches!(
            parse_expr("flags & 0x0F").kind,
            ExprKind::Binary {
                op: BinaryOp::BitAnd,
                ..
            }
        ));
    }

    #[test]
    fn test_shl() {
        assert!(matches!(
            parse_expr("x << 2").kind,
            ExprKind::Binary {
                op: BinaryOp::Shl,
                ..
            }
        ));
    }

    // --- Call in expression ---

    #[test]
    fn test_call_in_expr() {
        let e = parse_expr("eth.has_rx()");
        match e.kind {
            ExprKind::Call(c) => {
                assert_eq!(c.alias, "eth");
                assert_eq!(c.fn_name, "has_rx");
                assert!(c.args.is_empty());
            }
            other => panic!("expected ExprKind::Call, got {other:?}"),
        }
    }

    #[test]
    fn test_call_with_arg() {
        let e = parse_expr("eth.isforward(pkt)");
        match e.kind {
            ExprKind::Call(c) => {
                assert_eq!(c.fn_name, "isforward");
                assert!(matches!(c.args[0].kind, ExprKind::Var(ref n) if n == "pkt"));
            }
            other => panic!("expected ExprKind::Call, got {other:?}"),
        }
    }

    // --- Span checks ---

    #[test]
    fn test_span_non_empty() {
        let src = "a + b";
        let mut remaining = new_input(src);
        let start = 0usize;
        let _ = parse(&mut remaining).unwrap();
        let end = remaining.current_token_start();
        assert!(end > start, "span should be non-empty");
    }

    // --- Backward-compat call_expr tests ---

    #[test]
    fn test_call_expr_basic() {
        let mut remaining = new_input("eth.send_packet()");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "send_packet");
        assert!(cexpr.args.is_empty());
        assert_eq!(**remaining, "");
    }

    #[test]
    fn test_call_expr_single_arg() {
        let mut remaining = new_input("eth.handle_irq(eth)");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "handle_irq");
        assert!(matches!(cexpr.args[0].kind, ExprKind::Var(ref n) if n == "eth"));
    }

    #[test]
    fn test_call_expr_multiple_args() {
        let mut remaining = new_input("ethc.reply(req, len, resp)");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.fn_name, "reply");
        assert_eq!(cexpr.args.len(), 3);
    }

    #[test]
    fn test_call_expr_rejects_ws_around_dot() {
        let mut remaining = new_input("drv . start()");
        assert!(call_expr(&mut remaining).is_err());
    }

    #[test]
    fn test_call_expr_rejects_ws_before_paren() {
        let mut remaining = new_input("drv.start ()");
        assert!(call_expr(&mut remaining).is_err());
    }

    #[test]
    fn test_parse_dispatches_var() {
        let mut remaining = new_input("my_var");
        let expr = parse(&mut remaining).unwrap();
        assert!(matches!(expr.kind, ExprKind::Var(ref n) if n == "my_var"));
    }

    #[test]
    fn test_address_arithmetic() {
        // ring_buffer.vaddr + sizeof(rbd) * RBD_COUNT — parsed as binary tree
        let src = "base + n * 4";
        let e = parse_expr(src);
        // + at root, * on right
        match e.kind {
            ExprKind::Binary {
                op: BinaryOp::Add,
                rhs,
                ..
            } => {
                assert!(matches!(
                    rhs.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
            }
            other => panic!("expected Add, got {other:?}"),
        }
    }

    // --- Field access ---

    #[test]
    fn test_field_access() {
        let e = parse_expr("ring_buf.vaddr");
        match e.kind {
            ExprKind::Field { expr, field } => {
                assert_eq!(field, "vaddr");
                assert!(matches!(expr.kind, ExprKind::Var(ref n) if n == "ring_buf"));
            }
            other => panic!("expected Field, got {other:?}"),
        }
    }

    #[test]
    fn test_field_access_in_binary() {
        // ring_buf.vaddr + offset
        let e = parse_expr("ring_buf.vaddr + offset");
        assert!(matches!(
            e.kind,
            ExprKind::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
    }

    #[test]
    fn test_field_access_rejects_int_literal() {
        let mut remaining = new_input("42.foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_sizeof() {
        let mut remaining = new_input("sizeof(int).foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_binary() {
        let mut remaining = new_input("(a + b).foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_unary() {
        let mut remaining = new_input("(-x).foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_chain_still_valid() {
        // a.b.c chains: Field(Field(Var("a"), "b"), "c")
        let e = parse_expr("a.b.c");
        match e.kind {
            ExprKind::Field { expr, field } => {
                assert_eq!(field, "c");
                match expr.kind {
                    ExprKind::Field { expr, field } => {
                        assert_eq!(field, "b");
                        assert!(matches!(expr.kind, ExprKind::Var(ref n) if n == "a"));
                    }
                    other => panic!("expected inner Field, got {other:?}"),
                }
            }
            other => panic!("expected Field, got {other:?}"),
        }
    }

    #[test]
    fn test_field_access_on_call_still_valid() {
        let e = parse_expr("eth.get_buf().addr");
        match e.kind {
            ExprKind::Field { expr, field } => {
                assert_eq!(field, "addr");
                assert!(matches!(expr.kind, ExprKind::Call(_)));
            }
            other => panic!("expected Field, got {other:?}"),
        }
    }

    // --- Recursion-depth guard (#297) ---

    #[test]
    fn test_deep_paren_nesting_rejected_cleanly() {
        // Well past operand's depth limit (64) — must fail with a
        // clean parse error, not overflow the stack.
        let depth = 300;
        let src = format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
        let mut remaining = new_input(&src);
        let err = parse(&mut remaining).expect_err("deeply nested parens should be rejected");
        let msg = err.to_string().to_lowercase();
        assert!(
            msg.contains("nest"),
            "expected a nesting-depth message, got: {msg}"
        );
    }

    #[test]
    fn test_deep_call_nesting_rejected_cleanly() {
        // Nested call arguments (f(f(f(...)))) recurse through `primary`
        // exactly like parens — same guard, same chokepoint.
        let depth = 300;
        let mut src = "x.f(".repeat(depth) + "1";
        src.push_str(&")".repeat(depth));
        let mut remaining = new_input(&src);
        let err = parse(&mut remaining).expect_err("deeply nested calls should be rejected");
        assert!(err.to_string().to_lowercase().contains("nest"));
    }

    #[test]
    fn test_long_flat_expression_still_parses() {
        // A long *flat* chain (no nesting) must not trip the depth guard
        // regardless of length — live depth never exceeds 1 for it.
        let terms = 2000;
        let src = vec!["1"; terms].join("+");
        let mut remaining = new_input(&src);
        assert!(parse(&mut remaining).is_ok());
    }
}
