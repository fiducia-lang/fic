//! The operators' typing rules: which operands each takes, and its result.
//! Both sides of an arithmetic, bitwise or comparison operator have one
//! type: the self-typed side is typed first, the other takes its type.

use std::ops::Range;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::error::Diagnostic;
use crate::rast;

use super::expr::{expr, integer, rank, Expr, ExprKind};
use super::scope::Scope;
use super::ty::Ty;

/// An integer or address expectation, for an operand; none otherwise.
fn integer_hint(expect: Option<&Ty>) -> Option<&Ty> {
    expect.filter(|t| t.integer().is_some() || matches!(t, Ty::Addr(_)))
}

pub(super) fn unary(
    op: UnaryOp,
    operand: &rast::Expr,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(ExprKind, Ty)> {
    let hint = match op {
        UnaryOp::Not => None,
        UnaryOp::Neg | UnaryOp::BitNot => integer_hint(expect),
    };
    // `-128` is one literal: its range is checked negated, so `int8`
    // takes it (as Rust does) and `uint` does not.
    if op == UnaryOp::Neg {
        let v = match &operand.kind {
            rast::ExprKind::Lit(Lit::Int(v)) => Some(v.checked_neg()),
            rast::ExprKind::Lit(Lit::Hex(v)) => {
                Some(i64::try_from(*v).ok().and_then(i64::checked_neg))
            }
            _ => None,
        };
        if let Some(v) = v {
            let Some(v) = v else {
                cx.fail(errors, "a negated literal must fit int64", span);
                return None;
            };
            let ty = integer(v, hint, span, cx, errors)?;
            let rast::ExprKind::Lit(lit) = &operand.kind else {
                unreachable!("a literal")
            };
            let o = Expr {
                kind: ExprKind::Lit(lit.clone()),
                ty: ty.clone(),
                span: operand.span.clone(),
            };
            return Some((
                ExprKind::Unary {
                    op,
                    operand: Box::new(o),
                },
                ty,
            ));
        }
    }
    let o = expr(operand, hint, cx, errors)?;
    let defined = match (op, o.ty.integer()) {
        (UnaryOp::Not, _) => o.ty == Ty::BOOL,
        (UnaryOp::Neg, Some(p)) => p.is_signed(),
        (UnaryOp::BitNot, Some(_)) => true,
        (UnaryOp::Neg | UnaryOp::BitNot, None) => false,
    };
    if !defined {
        let what = match (op, o.ty.integer()) {
            (UnaryOp::Neg, Some(_)) => format!("unsigned type '{}'", cx.show(&o.ty)),
            _ => format!("'{}'", cx.show(&o.ty)),
        };
        cx.fail(
            errors,
            &format!("'{}' is not defined on {what}", op.symbol()),
            span,
        );
        return None;
    }
    let ty = if op == UnaryOp::Not {
        Ty::BOOL
    } else {
        o.ty.clone()
    };
    Some((
        ExprKind::Unary {
            op,
            operand: Box::new(o),
        },
        ty,
    ))
}

pub(super) fn binary(
    op: BinaryOp,
    lhs: &rast::Expr,
    rhs: &rast::Expr,
    expect: Option<&Ty>,
    span: &Range<usize>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(ExprKind, Ty)> {
    use BinaryOp as B;
    let (l, r, ty) = match op {
        B::And | B::Or => {
            let l = expr(lhs, Some(&Ty::BOOL), cx, errors)?;
            let r = expr(rhs, Some(&Ty::BOOL), cx, errors)?;
            (l, r, Ty::BOOL)
        }
        B::Eq | B::Ne => {
            let (l, r) = operands(op, lhs, rhs, None, cx, errors)?;
            if !matches!(l.ty, Ty::Prim(_) | Ty::Addr(_)) {
                cx.fail(
                    errors,
                    &format!("cannot compare values of type '{}'", cx.show(&l.ty)),
                    span,
                );
                return None;
            }
            (l, r, Ty::BOOL)
        }
        B::Lt | B::Le | B::Gt | B::Ge => {
            let (l, r) = operands(op, lhs, rhs, None, cx, errors)?;
            if l.ty.integer().is_none() && !matches!(l.ty, Ty::Addr(_)) {
                cx.fail(
                    errors,
                    &format!("'{}' is not defined on '{}'", op.symbol(), cx.show(&l.ty)),
                    span,
                );
                return None;
            }
            (l, r, Ty::BOOL)
        }
        _ => {
            // Arithmetic, bitwise, shifts: one integer type on both sides,
            // or an address plus or minus an integer.
            let (l, r) = operands(op, lhs, rhs, integer_hint(expect), cx, errors)?;
            let defined = match (&l.ty, op) {
                (Ty::Addr(_), B::Add | B::Sub) => r.ty.integer().is_some(),
                _ => l.ty.integer().is_some() && l.ty == r.ty,
            };
            if !defined {
                let found = if l.ty == r.ty {
                    format!("'{}'", cx.show(&l.ty))
                } else {
                    format!("'{}' and '{}'", cx.show(&l.ty), cx.show(&r.ty))
                };
                cx.fail(
                    errors,
                    &format!("'{}' is not defined on {found}", op.symbol()),
                    span,
                );
                return None;
            }
            let ty = l.ty.clone();
            (l, r, ty)
        }
    };
    Some((
        ExprKind::Binary {
            op,
            lhs: Box::new(l),
            rhs: Box::new(r),
        },
        ty,
    ))
}

/// The two operands of `op`: the side with more type of its own first
/// (`expr::rank`; the left one when equal), the other takes the type
/// `op` pairs with it: the same type; beside an address, any address, or
/// under `+`/`-` an integer of its own type.
fn operands(
    op: BinaryOp,
    lhs: &rast::Expr,
    rhs: &rast::Expr,
    hint: Option<&Ty>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(Expr, Expr)> {
    let partner = |ty: &Ty| match (ty, op) {
        (Ty::Addr(_), BinaryOp::Add | BinaryOp::Sub) => None,
        (Ty::Addr(_), _) => Some(Ty::Addr(None)),
        _ => Some(ty.clone()),
    };
    if rank(lhs) >= rank(rhs) {
        let l = expr(lhs, hint, cx, errors)?;
        let r = expr(rhs, partner(&l.ty).as_ref(), cx, errors)?;
        Some((l, r))
    } else {
        let r = expr(rhs, hint, cx, errors)?;
        let l = expr(lhs, partner(&r.ty).as_ref(), cx, errors)?;
        Some((l, r))
    }
}
