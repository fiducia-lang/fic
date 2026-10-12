//! The operators' typing rules: which operands each takes, and its result.
//! Both sides of an arithmetic, bitwise or comparison operator have one
//! type: the self-typed side is typed first, the other takes its type.

use std::ops::Range;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::error::Diagnostic;
use crate::rast;

use super::expr::{expr, Expr, ExprKind};
use super::scope::Scope;
use super::ty::Ty;

/// Whether `e` has a type of its own, or takes the expected one.
fn self_typed(e: &rast::Expr, cx: &Scope<'_>) -> bool {
    use rast::ExprKind as K;
    match &e.kind {
        K::Lit(Lit::Int(_) | Lit::Hex(_)) | K::Sizeof(_) => false,
        K::Call { callee, .. } => cx.signature(callee).is_some(),
        _ => true,
    }
}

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
            let (l, r) = operands(lhs, rhs, None, cx, errors)?;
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
            let (l, r) = operands(lhs, rhs, None, cx, errors)?;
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
            let hint = integer_hint(expect);
            let (l, r) = if self_typed(lhs, cx) {
                let l = expr(lhs, hint, cx, errors)?;
                let r = match (&l.ty, op) {
                    (Ty::Addr(_), B::Add | B::Sub) => expr(rhs, None, cx, errors)?,
                    _ => expr(rhs, Some(&l.ty), cx, errors)?,
                };
                (l, r)
            } else {
                let r = expr(rhs, hint, cx, errors)?;
                let l = expr(lhs, Some(&r.ty), cx, errors)?;
                (l, r)
            };
            let defined = match (&l.ty, op) {
                (Ty::Addr(_), B::Add | B::Sub) => r.ty.integer().is_some(),
                _ => l.ty.integer().is_some(),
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

/// Two operands of one type: the self-typed side first, the other takes
/// its type.
fn operands(
    lhs: &rast::Expr,
    rhs: &rast::Expr,
    hint: Option<&Ty>,
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(Expr, Expr)> {
    if self_typed(lhs, cx) {
        let l = expr(lhs, hint, cx, errors)?;
        let r = expr(rhs, Some(&l.ty), cx, errors)?;
        Some((l, r))
    } else {
        let r = expr(rhs, hint, cx, errors)?;
        let l = expr(lhs, Some(&r.ty), cx, errors)?;
        Some((l, r))
    }
}
