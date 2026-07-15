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
    alt, delimited, expression, not, peek, preceded, separated, seq, terminated, Infix, Postfix,
    Prefix,
};
use winnow::error::{ContextError, ErrMode, StrContext, StrContextValue};
use winnow::Parser;

use winnow::ascii::dec_uint;

use crate::ast::{BinaryOp, CExpr, Expr, Lit, Spanned, UnaryOp};
use crate::parser::lexer::{bool_literal, hex, identifier, reserved, ws};
use crate::parser::types::parse as parse_type;
use crate::parser::PResult;

// ============================================================================
// Parsers
// ============================================================================

/// Parse a call expression: `alias '.' fn_name '(' args ')'`.
///
/// Arguments are comma-separated full expressions.
pub fn call_expr<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CExpr> + 'i {
    move |input: &mut &'i str| {
        seq!(CExpr {
            alias: terminated(identifier.map(str::to_string), '.'),
            fn_name: identifier.map(str::to_string),
            _: ('(', ws),
            args: separated(0.., parse(full_input), (ws, ',', ws)),
            _: (ws, ')'),
        })
        .parse_next(input)
    }
}

/// Parse a `sizeof(T)` expression.
fn sizeof_expr<'i>(input: &mut &'i str) -> PResult<Expr> {
    preceded(
        (reserved("sizeof"), ws, '(', ws),
        terminated(parse_type.map(Expr::Sizeof), (ws, ')')),
    )
    .parse_next(input)
}

/// Parse a literal: hex (tried first, so `0x...` isn't mis-parsed as `0`),
/// then unsigned decimal (winnow's `dec_uint`), then bool.
///
/// Literals are deliberately unsigned (`dec_uint`, not `dec_int`):
/// negation is a semantic operation, not a lexical one. `-` in expression
/// position is the unary `Neg` operator, tried before literals in
/// `primary`.
///
/// Compilation: keeps the tokenizer deterministic (`-` is always an
/// operator — it also prefixes `->` and `-->`), avoids the C-style
/// `INT_MIN` literal wart (the magnitude either fits or errors), and
/// gives constant folding and codegen a single checked path for negative
/// values (`Unary(Neg, e)` covers `-1`, `-x`, `-CONST` alike).
///
/// Formalisation: the term algebra has one literal constructor over ℕ
/// plus `Neg`, so each integer expression has a unique representation
/// (no `Lit(-5)` vs `Neg(Lit 5)` equivalence obligations), inductions
/// have one fewer case, and the grammar stays constructor-for-constructor
/// faithful to `CoreFi`’s `aop` rules (numerals nonnegative, negation an
/// operator) — mirroring how Lean/Coq construct their own integers.
///
/// Range checking against a declared type (e.g. `const X: int8 = -128`)
/// happens after folding, in `pass/data.rs`, where the declared width is
/// known.
fn literal<'i>(input: &mut &'i str) -> PResult<Expr> {
    alt((
        hex.map(|v| Expr::Lit(Lit::Hex(v))),
        dec_uint::<_, u64, _>
            .try_map(i64::try_from)
            .map(|v| Expr::Lit(Lit::Int(v))),
        bool_literal.map(|b| Expr::Lit(Lit::Bool(b))),
    ))
    .parse_next(input)
}

/// Parse a primary (atom) expression, wrapped in `Spanned`.
///
/// Tried in order: grouping parens, sizeof, call (requires `.` + `()`),
/// literal, then bare identifier. Call must come before identifier
/// since both start with an identifier token. Unary and binary operators
/// and postfix field access are no longer handled here — they're
/// registered directly on the `expression()` combinator in [`expr_parser`].
///
/// Grouping `(e)` re-enters the precedence climb at the top and yields
/// the inner expression — no AST node. Needed wherever C precedence
/// works against the intent, e.g. the bitmask-test idiom
/// `(eir & (1 << 25)) != 0` (`&` binds looser than `!=`).
fn atom<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Spanned<Expr>> + 'i {
    move |input: &mut &'i str| {
        // `expression()` doesn't skip whitespace between tokens itself —
        // unlike the old hand-written pratt() loop, which called `ws`
        // between every lhs/operator/rhs step, each piece registered on
        // `expression()` has to consume its own leading whitespace.
        let _ = ws.parse_next(input);
        let start = full_input.len() - input.len();
        let node = alt((
            delimited(('(', ws), expr_parser(full_input), (ws, ')')).map(|s| s.node),
            sizeof_expr,
            call_expr(full_input).map(Expr::Call),
            literal,
            identifier.map(|s| Expr::Var(s.to_string())),
        ))
        .parse_next(input)?;
        let end = full_input.len() - input.len();
        Ok(Spanned {
            node,
            span: start..end,
        })
    }
}

/// Parse a unary operator token: `-`, `!`, or `~`.
///
/// `-` must not consume the `->` process arrow.
fn unary_op_token<'i>(input: &mut &'i str) -> PResult<UnaryOp> {
    alt((
        terminated('-', not(peek('>'))).value(UnaryOp::Neg),
        '!'.value(UnaryOp::Not),
        '~'.value(UnaryOp::BitNot),
    ))
    .parse_next(input)
}

/// Try to parse a binary operator.
///
/// Two-character tokens are tried before their single-character prefixes to
/// avoid partial matches (e.g. `<<` before `<`, `&&` before `&`).
fn binary_op<'i>(input: &mut &'i str) -> PResult<BinaryOp> {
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

/// Binding power for postfix field access — tighter than every unary/binary
/// operator (level 11 in the doc table), so `.field` always applies first.
const FIELD_ACCESS_PREC: i64 = 20;

/// Binding power for unary operators (level 11 in the doc table).
const UNARY_PREC: i64 = 11;

/// Build a `cut_err`-equivalent `ContextError` for an invalid `.field` base,
/// for use inside a postfix-operator closure (which returns a plain
/// `Result<O, ContextError>`, not a sub-parser `cut_err` can wrap).
fn field_base_error(e: &Expr) -> ErrMode<ContextError> {
    let mut err = ContextError::new();
    err.push(StrContext::Label("field access"));
    err.push(StrContext::Expected(StrContextValue::Description(
        field_base_error_msg(e),
    )));
    ErrMode::Cut(err)
}

/// Build a unary node — shared by the three per-variant wrapper `fn`s below.
/// Never fails (unlike [`apply_field`]), so it returns the node directly;
/// the wrapper `fn`s below are the ones with the `Result`-returning
/// signature `Prefix` requires.
fn apply_unary(op: UnaryOp, operand: Spanned<Expr>) -> Spanned<Expr> {
    let span = operand.span.clone();
    Spanned {
        node: Expr::Unary {
            op,
            operand: Box::new(operand),
        },
        span,
    }
}

/// One non-capturing `fn` per `UnaryOp` variant — same reason as
/// `binary_wrapper!` below: `Prefix`'s slot can't carry "which operator"
/// as captured data, only as a hardcoded literal per function.
#[allow(clippy::unnecessary_wraps)] // must match Prefix's required fn(&mut I, O) -> Result<O, E> signature
fn prefix_neg(
    _input: &mut &str,
    operand: Spanned<Expr>,
) -> Result<Spanned<Expr>, ErrMode<ContextError>> {
    Ok(apply_unary(UnaryOp::Neg, operand))
}
#[allow(clippy::unnecessary_wraps)]
fn prefix_not(
    _input: &mut &str,
    operand: Spanned<Expr>,
) -> Result<Spanned<Expr>, ErrMode<ContextError>> {
    Ok(apply_unary(UnaryOp::Not, operand))
}
#[allow(clippy::unnecessary_wraps)]
fn prefix_bitnot(
    _input: &mut &str,
    operand: Spanned<Expr>,
) -> Result<Spanned<Expr>, ErrMode<ContextError>> {
    Ok(apply_unary(UnaryOp::BitNot, operand))
}

fn prefix_entry<'i>(op: UnaryOp) -> Prefix<&'i str, Spanned<Expr>, ErrMode<ContextError>> {
    match op {
        UnaryOp::Neg => Prefix(UNARY_PREC, prefix_neg),
        UnaryOp::Not => Prefix(UNARY_PREC, prefix_not),
        UnaryOp::BitNot => Prefix(UNARY_PREC, prefix_bitnot),
    }
}

/// Build a binary node — same never-fails shape as [`apply_unary`].
fn apply_binary(op: BinaryOp, lhs: Spanned<Expr>, rhs: Spanned<Expr>) -> Spanned<Expr> {
    let span = lhs.span.start..rhs.span.end;
    Spanned {
        node: Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

/// Generate one non-capturing `fn` per concrete operator variant, each just
/// forwarding a compile-time-constant `BinaryOp`/`UnaryOp` to the shared
/// builder — required because `winnow::combinator::expression`'s
/// `Prefix`/`Infix`/`Postfix` slots demand a plain `fn` pointer with the
/// signature `fn(&mut I, ...) -> Result<O, E>`. There is no way to pass
/// "which operator matched" as data into a single shared function — the
/// selector's matched value is discarded; only the raw stream (for further
/// custom parsing) and the operand(s) are available. So each operator needs
/// its own hardcoded, capture-free function, dispatched on by matching the
/// literal token text before choosing which wrapper's `Infix`/`Prefix` value
/// to hand back — one macro-generated function per operator, in place of
/// the single generic `op.prec()`-driven construction the old `pratt()` used.
macro_rules! binary_wrapper {
    ($name:ident, $variant:ident) => {
        #[allow(clippy::unnecessary_wraps)] // must match Infix's required fn signature
        fn $name(
            _input: &mut &str,
            lhs: Spanned<Expr>,
            rhs: Spanned<Expr>,
        ) -> Result<Spanned<Expr>, ErrMode<ContextError>> {
            Ok(apply_binary(BinaryOp::$variant, lhs, rhs))
        }
    };
}

binary_wrapper!(infix_add, Add);
binary_wrapper!(infix_sub, Sub);
binary_wrapper!(infix_mul, Mul);
binary_wrapper!(infix_div, Div);
binary_wrapper!(infix_mod, Mod);
binary_wrapper!(infix_eq, Eq);
binary_wrapper!(infix_ne, Ne);
binary_wrapper!(infix_lt, Lt);
binary_wrapper!(infix_le, Le);
binary_wrapper!(infix_gt, Gt);
binary_wrapper!(infix_ge, Ge);
binary_wrapper!(infix_and, And);
binary_wrapper!(infix_or, Or);
binary_wrapper!(infix_bitand, BitAnd);
binary_wrapper!(infix_bitor, BitOr);
binary_wrapper!(infix_bitxor, BitXor);
binary_wrapper!(infix_shl, Shl);
binary_wrapper!(infix_shr, Shr);

fn infix_entry<'i>(op: BinaryOp) -> Infix<&'i str, Spanned<Expr>, ErrMode<ContextError>> {
    let prec = i64::from(op.prec());
    match op {
        BinaryOp::Add => Infix::Left(prec, infix_add),
        BinaryOp::Sub => Infix::Left(prec, infix_sub),
        BinaryOp::Mul => Infix::Left(prec, infix_mul),
        BinaryOp::Div => Infix::Left(prec, infix_div),
        BinaryOp::Mod => Infix::Left(prec, infix_mod),
        BinaryOp::Eq => Infix::Left(prec, infix_eq),
        BinaryOp::Ne => Infix::Left(prec, infix_ne),
        BinaryOp::Lt => Infix::Left(prec, infix_lt),
        BinaryOp::Le => Infix::Left(prec, infix_le),
        BinaryOp::Gt => Infix::Left(prec, infix_gt),
        BinaryOp::Ge => Infix::Left(prec, infix_ge),
        BinaryOp::And => Infix::Left(prec, infix_and),
        BinaryOp::Or => Infix::Left(prec, infix_or),
        BinaryOp::BitAnd => Infix::Left(prec, infix_bitand),
        BinaryOp::BitOr => Infix::Left(prec, infix_bitor),
        BinaryOp::BitXor => Infix::Left(prec, infix_bitxor),
        BinaryOp::Shl => Infix::Left(prec, infix_shl),
        BinaryOp::Shr => Infix::Left(prec, infix_shr),
    }
}

/// Apply postfix field access.
///
/// Unlike the binary/unary cases, the field *name* is data the framework
/// has nowhere to carry through a capture-free fn — so the selector only
/// recognizes the leading `.`, and the identifier itself is parsed here,
/// using the `&mut I` stream access every operator function gets (the same
/// mechanism a real prefix/postfix operator would use to consume more than
/// one fixed token).
fn apply_field<'i>(
    input: &mut &'i str,
    operand: Spanned<Expr>,
) -> Result<Spanned<Expr>, ErrMode<ContextError>> {
    if !is_fieldable(&operand.node) {
        return Err(field_base_error(&operand.node));
    }
    let field = preceded(ws, identifier).parse_next(input)?;
    let span = operand.span.clone();
    Ok(Spanned {
        node: Expr::Field {
            expr: Box::new(operand),
            field: field.to_string(),
        },
        span,
    })
}

/// Expression parser built on winnow's `expression()` Pratt combinator.
///
/// The value threaded through prefix/infix/postfix operators is
/// `Spanned<Expr>` itself (not bare `Expr`) — `expression()`'s operand type
/// is fully generic, so spans ride along for free: each operator closure
/// combines its operands' `span`s into the new node's span, rather than
/// hand-tracking offsets around a recursive `pratt()` call as before.
fn expr_parser<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Spanned<Expr>> + 'i {
    move |input: &mut &'i str| {
        expression(atom(full_input))
            .prefix(preceded(ws, unary_op_token).map(prefix_entry))
            .infix(preceded(ws, binary_op).map(infix_entry))
            .postfix(preceded(ws, '.').value(Postfix(FIELD_ACCESS_PREC, apply_field)))
            .parse_next(input)
    }
}

/// Is `e` a valid base for field access (`e.field`)?
///
/// Field access is only meaningful on something that can carry fields: a
/// variable (`ring_buf`), a call returning a struct-typed value
/// (`eth.get_buf()`), or a chain of prior field accesses (`a.b`, for `a.b.c`).
/// A literal, `sizeof`, or an arithmetic/unary result has no fields. This is
/// a structural property decidable without a type environment, so it's
/// checked here at parse time — mirroring `is_boolean_shaped` in
/// `src/parser/process.rs`, which rejects `Lit`/`Sizeof` top-nodes for
/// guards the same way.
fn is_fieldable(e: &Expr) -> bool {
    matches!(e, Expr::Var(_) | Expr::Call(_) | Expr::Field { .. })
}

/// Static diagnostic text for a `.field` applied to a non-fieldable base.
///
/// `StrContextValue::Description` only accepts `&'static str`, so the
/// message is chosen by shape rather than built dynamically.
fn field_base_error_msg(e: &Expr) -> &'static str {
    match e {
        Expr::Lit(_) => "field access requires a variable or call on the left, found a literal",
        Expr::Sizeof(_) => {
            "field access requires a variable or call on the left, found `sizeof(...)`"
        }
        Expr::Unary { .. } => {
            "field access requires a variable or call on the left, found a unary expression"
        }
        Expr::Binary { .. } => {
            "field access requires a variable or call on the left, found a binary expression"
        }
        Expr::Var(_) | Expr::Call(_) | Expr::Field { .. } => {
            unreachable!("is_fieldable bases never reach field_base_error_msg")
        }
    }
}

/// Parse a full expression.
///
/// Entry point for the Fiducia expression language. Returns an `Expr`
/// node (without an outer `Spanned` wrapper — callers that need spans
/// should record byte offsets around this call).
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Expr> + 'i {
    move |input: &mut &'i str| expr_parser(full_input).parse_next(input).map(|s| s.node)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{PrimitiveType, Type};

    #[test]
    fn test_grouping_parens() {
        // Parens override precedence and add no AST node.
        let e = parse_expr("(a + b) * c");
        let Expr::Binary {
            op: BinaryOp::Mul,
            lhs,
            ..
        } = e
        else {
            panic!("expected Mul at top")
        };
        assert!(matches!(
            lhs.node,
            Expr::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));

        // The C-precedence bitmask idiom is now writable.
        let e = parse_expr("(eir & (1 << 25)) != 0");
        assert!(matches!(
            e,
            Expr::Binary {
                op: BinaryOp::Ne,
                ..
            }
        ));

        // Nested + redundant parens collapse to the inner expression.
        let e = parse_expr("((x))");
        assert!(matches!(e, Expr::Var(ref n) if n == "x"));
    }

    #[test]
    fn test_unclosed_paren_rejected() {
        let mut remaining = "(a + b";
        assert!(parse("(a + b")(&mut remaining).is_err());
    }

    fn parse_expr(src: &str) -> Expr {
        let mut remaining = src;
        parse(src)(&mut remaining).expect("parse failed")
    }

    // --- Literals ---

    #[test]
    fn test_int_literal_decimal() {
        assert_eq!(parse_expr("42"), Expr::Lit(Lit::Int(42)));
    }

    #[test]
    fn test_int_literal_zero() {
        assert_eq!(parse_expr("0"), Expr::Lit(Lit::Int(0)));
    }

    #[test]
    fn test_hex_literal() {
        assert_eq!(parse_expr("0xFF"), Expr::Lit(Lit::Hex(255)));
    }

    #[test]
    fn test_hex_literal_with_underscores() {
        assert_eq!(parse_expr("0x3_000_000"), Expr::Lit(Lit::Hex(0x3_000_000)));
    }

    #[test]
    fn test_bool_literal_true() {
        assert_eq!(parse_expr("true"), Expr::Lit(Lit::Bool(true)));
    }

    #[test]
    fn test_bool_literal_false() {
        assert_eq!(parse_expr("false"), Expr::Lit(Lit::Bool(false)));
    }

    // --- Variable ---

    #[test]
    fn test_var() {
        assert_eq!(parse_expr("my_var"), Expr::Var("my_var".to_string()));
    }

    // --- sizeof ---

    #[test]
    fn test_sizeof_int() {
        assert_eq!(
            parse_expr("sizeof(int)"),
            Expr::Sizeof(Type::Primitive(PrimitiveType::Int))
        );
    }

    #[test]
    fn test_sizeof_uint32() {
        assert_eq!(
            parse_expr("sizeof(uint32)"),
            Expr::Sizeof(Type::Primitive(PrimitiveType::UInt32))
        );
    }

    // --- Unary ---

    #[test]
    fn test_unary_neg() {
        let e = parse_expr("-x");
        assert!(matches!(
            e,
            Expr::Unary {
                op: UnaryOp::Neg,
                ..
            }
        ));
    }

    #[test]
    fn test_unary_not() {
        let e = parse_expr("!flag");
        assert!(matches!(
            e,
            Expr::Unary {
                op: UnaryOp::Not,
                ..
            }
        ));
    }

    #[test]
    fn test_unary_bitnot() {
        let e = parse_expr("~mask");
        assert!(matches!(
            e,
            Expr::Unary {
                op: UnaryOp::BitNot,
                ..
            }
        ));
    }

    // --- Binary arithmetic ---

    #[test]
    fn test_binary_add() {
        let e = parse_expr("a + 1");
        match e {
            Expr::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert_eq!(lhs.node, Expr::Var("a".to_string()));
                assert_eq!(rhs.node, Expr::Lit(Lit::Int(1)));
            }
            _ => panic!("expected Add, got {e:?}"),
        }
    }

    #[test]
    fn test_binary_sub() {
        let e = parse_expr("x - 2");
        assert!(matches!(
            e,
            Expr::Binary {
                op: BinaryOp::Sub,
                ..
            }
        ));
    }

    #[test]
    fn test_binary_mul() {
        let e = parse_expr("n * 4");
        assert!(matches!(
            e,
            Expr::Binary {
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
        match e {
            Expr::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert_eq!(lhs.node, Expr::Var("a".to_string()));
                assert!(matches!(
                    rhs.node,
                    Expr::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
            }
            _ => panic!("expected Add at root, got {e:?}"),
        }
    }

    #[test]
    fn test_precedence_mul_add() {
        // a * b + c  →  Add(Mul(a, b), c)
        let e = parse_expr("a * b + c");
        match e {
            Expr::Binary {
                op: BinaryOp::Add,
                lhs,
                rhs,
            } => {
                assert!(matches!(
                    lhs.node,
                    Expr::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
                assert_eq!(rhs.node, Expr::Var("c".to_string()));
            }
            _ => panic!("expected Add at root, got {e:?}"),
        }
    }

    #[test]
    fn test_precedence_comparison_over_logical() {
        // a < b && c > d  →  And(Lt(a,b), Gt(c,d))
        let e = parse_expr("a < b && c > d");
        assert!(matches!(
            e,
            Expr::Binary {
                op: BinaryOp::And,
                ..
            }
        ));
    }

    // --- Comparison ---

    #[test]
    fn test_eq() {
        assert!(matches!(
            parse_expr("x == 0"),
            Expr::Binary {
                op: BinaryOp::Eq,
                ..
            }
        ));
    }

    #[test]
    fn test_lt() {
        assert!(matches!(
            parse_expr("n < 10"),
            Expr::Binary {
                op: BinaryOp::Lt,
                ..
            }
        ));
    }

    #[test]
    fn test_le() {
        assert!(matches!(
            parse_expr("n <= 10"),
            Expr::Binary {
                op: BinaryOp::Le,
                ..
            }
        ));
    }

    // --- Logical ---

    #[test]
    fn test_logical_and() {
        assert!(matches!(
            parse_expr("a && b"),
            Expr::Binary {
                op: BinaryOp::And,
                ..
            }
        ));
    }

    #[test]
    fn test_logical_or() {
        assert!(matches!(
            parse_expr("x || y"),
            Expr::Binary {
                op: BinaryOp::Or,
                ..
            }
        ));
    }

    // --- Bitwise ---

    #[test]
    fn test_bitwise_and() {
        assert!(matches!(
            parse_expr("flags & 0x0F"),
            Expr::Binary {
                op: BinaryOp::BitAnd,
                ..
            }
        ));
    }

    #[test]
    fn test_shl() {
        assert!(matches!(
            parse_expr("x << 2"),
            Expr::Binary {
                op: BinaryOp::Shl,
                ..
            }
        ));
    }

    // --- Call in expression ---

    #[test]
    fn test_call_in_expr() {
        let e = parse_expr("eth.has_rx()");
        match e {
            Expr::Call(c) => {
                assert_eq!(c.alias, "eth");
                assert_eq!(c.fn_name, "has_rx");
                assert!(c.args.is_empty());
            }
            _ => panic!("expected Expr::Call, got {e:?}"),
        }
    }

    #[test]
    fn test_call_with_arg() {
        let e = parse_expr("eth.isforward(pkt)");
        match e {
            Expr::Call(c) => {
                assert_eq!(c.fn_name, "isforward");
                assert_eq!(c.args, vec![Expr::Var("pkt".to_string())]);
            }
            _ => panic!("expected Expr::Call"),
        }
    }

    // --- Span checks ---

    #[test]
    fn test_span_non_empty() {
        let src = "a + b";
        let mut remaining = src;
        let start = 0usize;
        let _ = parse(src)(&mut remaining).unwrap();
        let end = src.len() - remaining.len();
        assert!(end > start, "span should be non-empty");
    }

    // --- Backward-compat call_expr tests ---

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
    fn test_parse_dispatches_var() {
        let input = "my_var";
        let mut remaining = input;
        let expr = parse(input)(&mut remaining).unwrap();
        assert_eq!(expr, Expr::Var("my_var".to_string()));
    }

    #[test]
    fn test_address_arithmetic() {
        // ring_buffer.vaddr + sizeof(rbd) * RBD_COUNT — parsed as binary tree
        let src = "base + n * 4";
        let e = parse_expr(src);
        // + at root, * on right
        match e {
            Expr::Binary {
                op: BinaryOp::Add,
                rhs,
                ..
            } => {
                assert!(matches!(
                    rhs.node,
                    Expr::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
            }
            _ => panic!("expected Add, got {e:?}"),
        }
    }

    // --- Field access ---

    #[test]
    fn test_field_access() {
        let e = parse_expr("ring_buf.vaddr");
        match e {
            Expr::Field { expr, field } => {
                assert_eq!(field, "vaddr");
                assert_eq!(expr.node, Expr::Var("ring_buf".to_string()));
            }
            _ => panic!("expected Field, got {e:?}"),
        }
    }

    #[test]
    fn test_field_access_in_binary() {
        // ring_buf.vaddr + offset
        let e = parse_expr("ring_buf.vaddr + offset");
        assert!(matches!(
            e,
            Expr::Binary {
                op: BinaryOp::Add,
                ..
            }
        ));
    }

    #[test]
    fn test_field_access_rejects_int_literal() {
        let mut remaining = "42.foo";
        assert!(parse("42.foo")(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_sizeof() {
        let mut remaining = "sizeof(int).foo";
        assert!(parse("sizeof(int).foo")(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_binary() {
        let mut remaining = "(a + b).foo";
        assert!(parse("(a + b).foo")(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_rejects_unary() {
        let mut remaining = "(-x).foo";
        assert!(parse("(-x).foo")(&mut remaining).is_err());
    }

    #[test]
    fn test_field_access_chain_still_valid() {
        // a.b.c chains: Field(Field(Var("a"), "b"), "c")
        let e = parse_expr("a.b.c");
        match e {
            Expr::Field { expr, field } => {
                assert_eq!(field, "c");
                match expr.node {
                    Expr::Field { expr, field } => {
                        assert_eq!(field, "b");
                        assert_eq!(expr.node, Expr::Var("a".to_string()));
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
        match e {
            Expr::Field { expr, field } => {
                assert_eq!(field, "addr");
                assert!(matches!(expr.node, Expr::Call(_)));
            }
            other => panic!("expected Field, got {other:?}"),
        }
    }
}
