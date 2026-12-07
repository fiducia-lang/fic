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

use winnow::combinator::{
    alt, cut_err, delimited, fail, not, opt, peek, preceded, separated, seq, terminated,
};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use winnow::ascii::dec_uint;

use crate::ast::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
use crate::parser::lexer::{bool_literal, hex, identifier, reserved, ws, Input};
use crate::parser::types::parse as parse_type;
use crate::parser::PResult;

// ============================================================================
// Parsers
// ============================================================================

/// Parse a call expression: `alias '.' fn_name '(' args ')'`.
///
/// Arguments are comma-separated full expressions.
pub fn call_expr(input: &mut Input<'_>) -> PResult<CExpr> {
    let (mut call, span) = seq!(CExpr {
        alias: terminated(identifier.map(str::to_string), '.'),
        fn_name: identifier.map(str::to_string),
        _: ('(', ws),
        args: separated(0.., parse, (ws, ',', ws)),
        _: (ws, ')'),
        span: "".value(0..0usize),
    })
    .with_span()
    .parse_next(input)?;
    call.span = span;
    Ok(call)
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
/// Call must be tried before bare identifier — both start with an
/// identifier token. Grouping `(e)` re-enters the precedence climb and
/// yields the inner expression with no AST node of its own, e.g. for
/// `(eir & (1 << 25)) != 0` where C precedence works against intent.
fn primary(input: &mut Input<'_>) -> PResult<Expr> {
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

/// Parse a unary expression: (`-` | `!` | `~`) operand.
fn unary_expr(input: &mut Input<'_>) -> PResult<ExprKind> {
    seq!(ExprKind::Unary {
        op: alt((
            '-'.value(UnaryOp::Neg),
            '!'.value(UnaryOp::Not),
            '~'.value(UnaryOp::BitNot),
        )),
        _: ws,
        operand: operand.map(Box::new),
    })
    .parse_next(input)
}

/// A unary operator's operand: a primary and its `.field`s, which bind
/// tighter than the operator, as in C: `!c.ready` is `!(c.ready)`.
fn operand(input: &mut Input<'_>) -> PResult<Expr> {
    let mut base = primary.parse_next(input)?;
    loop {
        let before = *input;
        let _ = ws.parse_next(input);
        match field_access(base, input)? {
            Ok(field) => base = field,
            Err(base) => {
                *input = before;
                return Ok(base);
            }
        }
    }
}

/// `base.field`, when a `.field` is next; else `base` back, as `Err`.
fn field_access(base: Expr, input: &mut Input<'_>) -> PResult<Result<Expr, Expr>> {
    let Some((field, field_span)) =
        opt(preceded(('.', ws), identifier).with_span()).parse_next(input)?
    else {
        return Ok(Err(base));
    };
    if !is_fieldable(&base.kind) {
        return cut_err(fail::<_, Result<Expr, Expr>, _>)
            .context(StrContext::Label("field access"))
            .context(StrContext::Expected(StrContextValue::Description(
                field_base_error_msg(&base.kind),
            )))
            .parse_next(input);
    }
    let start = base.span.start;
    Ok(Ok(Expr {
        kind: ExprKind::Field {
            expr: Box::new(base),
            field: field.to_string(),
        },
        span: start..field_span.end,
    }))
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
        ExprKind::Cast { .. } => {
            "field access requires a variable or call on the left, found a cast"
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
            match field_access(lhs, input)? {
                Ok(field) => {
                    lhs = field;
                    continue;
                }
                Err(base) => lhs = base,
            }

            // A cast: `expr as T` — tighter than any binary op, so it binds
            // to the operand parsed so far; repeatable.
            if let Some((ty, ty_span)) =
                opt(preceded((reserved("as"), ws), parse_type).with_span()).parse_next(input)?
            {
                let start = lhs.span.start;
                lhs = Expr {
                    kind: ExprKind::Cast {
                        expr: Box::new(lhs),
                        ty,
                    },
                    span: start..ty_span.end,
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
    use winnow::stream::{LocatingSlice, Location};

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
        let mut remaining = LocatingSlice::new("(a + b");
        assert!(parse(&mut remaining).is_err());
    }

    fn parse_expr(src: &str) -> Expr {
        let mut remaining = LocatingSlice::new(src);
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

    /// `as` binds tighter than every binary operator and looser than
    /// unary: `a + x as uint` is `a + (x as uint)`, `-x as uint` is
    /// `(-x) as uint`; it repeats, and takes a field access first.
    #[test]
    fn test_cast_precedence() {
        let e = parse_expr("a + x as uint");
        let ExprKind::Binary {
            op: BinaryOp::Add,
            rhs,
            ..
        } = e.kind
        else {
            panic!("expected Add at root, got {:?}", e.kind);
        };
        assert!(matches!(
            rhs.kind,
            ExprKind::Cast {
                ty: Type::Primitive(PrimitiveType::UInt),
                ..
            }
        ));
        let e = parse_expr("-x as uint");
        let ExprKind::Cast { expr, .. } = e.kind else {
            panic!("expected Cast at root, got {:?}", e.kind);
        };
        assert!(matches!(expr.kind, ExprKind::Unary { .. }));
        let e = parse_expr("s.len as int8 as uint");
        let ExprKind::Cast { expr, ty } = e.kind else {
            panic!("expected Cast at root, got {:?}", e.kind);
        };
        assert_eq!(ty, Type::Primitive(PrimitiveType::UInt));
        let ExprKind::Cast { expr, .. } = expr.kind else {
            panic!("expected an inner Cast");
        };
        assert!(matches!(expr.kind, ExprKind::Field { .. }));
        assert_eq!(e.span, 0..21);
    }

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
        let mut remaining = LocatingSlice::new(src);
        let start = 0usize;
        let _ = parse(&mut remaining).unwrap();
        let end = remaining.current_token_start();
        assert!(end > start, "span should be non-empty");
    }

    // --- Backward-compat call_expr tests ---

    #[test]
    fn test_call_expr_basic() {
        let mut remaining = LocatingSlice::new("eth.send_packet()");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "send_packet");
        assert!(cexpr.args.is_empty());
        assert_eq!(*remaining, "");
    }

    #[test]
    fn test_call_expr_single_arg() {
        let mut remaining = LocatingSlice::new("eth.handle_irq(eth)");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.alias, "eth");
        assert_eq!(cexpr.fn_name, "handle_irq");
        assert!(matches!(cexpr.args[0].kind, ExprKind::Var(ref n) if n == "eth"));
    }

    #[test]
    fn test_call_expr_multiple_args() {
        let mut remaining = LocatingSlice::new("ethc.reply(req, len, resp)");
        let cexpr = call_expr(&mut remaining).unwrap();
        assert_eq!(cexpr.fn_name, "reply");
        assert_eq!(cexpr.args.len(), 3);
    }

    #[test]
    fn test_call_expr_rejects_ws_around_dot() {
        let mut remaining = LocatingSlice::new("drv . start()");
        assert!(call_expr(&mut remaining).is_err());
    }

    #[test]
    fn test_call_expr_rejects_ws_before_paren() {
        let mut remaining = LocatingSlice::new("drv.start ()");
        assert!(call_expr(&mut remaining).is_err());
    }

    #[test]
    fn test_parse_dispatches_var() {
        let mut remaining = LocatingSlice::new("my_var");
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

    /// A field binds tighter than a unary operator: `!c.ready` is
    /// `!(c.ready)`, and what follows it is still the operator's.
    #[test]
    fn a_field_binds_tighter_than_a_unary_operator() {
        let expr = parse_expr("!c.ready && -s.n.m < 0");
        let ExprKind::Binary { lhs, rhs, .. } = expr.kind else {
            panic!("expected `&&`");
        };
        let ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } = lhs.kind
        else {
            panic!("expected `!`, got {:?}", lhs.kind);
        };
        assert!(matches!(&operand.kind, ExprKind::Field { field, .. } if field == "ready"));
        let ExprKind::Binary { lhs: neg, .. } = rhs.kind else {
            panic!("expected `<`");
        };
        let ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } = neg.kind
        else {
            panic!("expected `-`, got {:?}", neg.kind);
        };
        assert!(matches!(&operand.kind, ExprKind::Field { field, .. } if field == "m"));
    }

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
        let mut remaining = LocatingSlice::new("42.foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_sizeof() {
        let mut remaining = LocatingSlice::new("sizeof(int).foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_binary() {
        let mut remaining = LocatingSlice::new("(a + b).foo");
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_unary() {
        let mut remaining = LocatingSlice::new("(-x).foo");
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
}
