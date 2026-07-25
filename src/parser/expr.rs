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
    alt, cut_err, delimited, fail, not, opt, peek, preceded, repeat, separated, seq, terminated,
};
use winnow::error::{StrContext, StrContextValue};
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

/// Parse a primary (atom) expression.
///
/// This is the sole re-entry point for expression nesting — both the
/// grouping-parens branch (`(e)`) and `call_expr`'s arguments (each a full
/// `parse`, which climbs back down to `primary`) recurse through here, so
/// it's the one place [`guard_depth`] needs wrapping around: an
/// adversarial `((((((...))))))`, or `f(f(f(f(...))))`, would otherwise
/// grow the Rust call stack without bound. `pratt`'s own recursion for a
/// binary operator's right-hand side is separate and unguarded on
/// purpose — it's bounded by the grammar's fixed ~10 precedence levels,
/// not by input length.
fn primary(input: &mut Input<'_>) -> PResult<Expr> {
    // 128 measured safe in a debug build's default test-thread stack (see
    // guard_depth's doc comment) — this chain (primary -> pratt ->
    // primary) is cheap per level, unlike process::atom's.
    guard_depth(primary_inner, 128).parse_next(input)
}

/// Call must be tried before bare identifier — both start with an
/// identifier token. Grouping `(e)` re-enters the precedence climb and
/// yields the inner expression with no AST node of its own, e.g. for
/// `(eir & (1 << 25)) != 0` where C precedence works against intent.
fn primary_inner(input: &mut Input<'_>) -> PResult<Expr> {
    alt((
        delimited(('(', ws), pratt(0), (ws, ')')).map(|e| e.kind),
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

/// Parse a unary expression: (`-` | `!` | `~`)+ primary.
///
/// Flattened rather than recursive (`repeat` collecting a flat `Vec`, then
/// a plain loop folding it into the nested `Unary` tree) instead of
/// `unary_expr` parsing one operator and recursing into `primary` for the
/// rest: a chain of unary operators is really a flat list in disguise, and
/// an adversarial `-----------------x` shouldn't cost one Rust stack frame
/// per `-`. Reproduces the same spans the recursive version gave: each
/// nested level's span used to come from its own independent `primary`
/// call re-entering `.with_span()`; here each op's own span (captured
/// during the `repeat`) supplies the start, and the parsed base's span end
/// is shared by every level, which is the same pairing.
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

    let mut acc = primary.parse_next(input)?;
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

/// Try to parse a binary operator.
///
/// Two-character tokens are tried before their single-character prefixes to
/// avoid partial matches (e.g. `<<` before `<`, `&&` before `&`).
fn binary_op(input: &mut Input<'_>) -> PResult<BinaryOp> {
    alt((
        alt((
            "<<".value(BinaryOp::Shl),
            ">>".value(BinaryOp::Shr),
            "<=".value(BinaryOp::Le),
            ">=".value(BinaryOp::Ge),
            "==".value(BinaryOp::Eq),
            "!=".value(BinaryOp::Ne),
            "&&".value(BinaryOp::And),
            "||".value(BinaryOp::Or),
        )),
        alt((
            alt((
                '+'.value(BinaryOp::Add),
                // `-` must not consume the `->` process arrow.
                terminated('-', not(peek('>'))).value(BinaryOp::Sub),
                '*'.value(BinaryOp::Mul),
                '/'.value(BinaryOp::Div),
                '%'.value(BinaryOp::Mod),
            )),
            alt((
                '<'.value(BinaryOp::Lt),
                '>'.value(BinaryOp::Gt),
                '&'.value(BinaryOp::BitAnd),
                '|'.value(BinaryOp::BitOr),
                '^'.value(BinaryOp::BitXor),
            )),
        )),
    ))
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

/// Pratt / precedence-climbing parser for expressions.
///
/// Parses a primary, then greedily consumes binary operators whose
/// precedence is at least `min_prec`, recursing for the right-hand side.
fn pratt<'i>(min_prec: u8) -> impl FnMut(&mut Input<'i>) -> PResult<Expr> + 'i {
    move |input: &mut Input<'i>| {
        let mut lhs = primary.parse_next(input)?;

        loop {
            let pre_ws = *input;
            let _ = ws.parse_next(input);

            // Postfix field access: `expr.field` — tighter than any binary op.
            if let Some((field, field_span)) =
                opt(preceded(('.', ws), identifier).with_span()).parse_next(input)?
            {
                if !is_fieldable(&lhs.kind) {
                    return cut_err(fail::<_, Expr, _>)
                        .context(StrContext::Label("field access"))
                        .context(StrContext::Expected(StrContextValue::Description(
                            field_base_error_msg(&lhs.kind),
                        )))
                        .parse_next(input);
                }
                let start = lhs.span.start;
                lhs = Expr {
                    kind: ExprKind::Field {
                        expr: Box::new(lhs),
                        field: field.to_string(),
                    },
                    span: start..field_span.end,
                };
                continue;
            }

            // Binary operator — must also clear this call's precedence floor.
            let Some(op) =
                opt(binary_op.verify(|op: &BinaryOp| op.prec() >= min_prec)).parse_next(input)?
            else {
                *input = pre_ws;
                break;
            };

            let _ = ws.parse_next(input);
            let rhs = pratt(op.prec() + 1).parse_next(input)?;

            let span = lhs.span.start..rhs.span.end;
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }

        Ok(lhs)
    }
}

/// Parse a full expression.
///
/// Entry point for the Fiducia expression language. The returned `Expr`
/// carries its own span, as does every nested sub-expression.
pub fn parse(input: &mut Input<'_>) -> PResult<Expr> {
    pratt(0).parse_next(input)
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
        // Well past guard_depth's MAX_DEPTH (128) — must fail with a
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
