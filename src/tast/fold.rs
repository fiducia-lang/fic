//! Folding a typed constant expression in its type.
//!
//! Every node has its type, so every value is a Rust integer of that
//! type ([`ConstValue`]) and every operation is Rust's checked one in it
//! (`ty::width`): `(200 + 100) - 100` overflows at the `+`, in `uint8`.
//! A `const`'s value folds this way, and so does every constant
//! subexpression of a body ([`constants`]): a constant overflow is a
//! compile error.

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::VarRef;
use crate::error::Diagnostic;
use crate::ty::value::ConstValue;
use crate::ty::width::Width;

use super::expr::{Expr, ExprKind};
use super::scope::Scope;
use super::ty::Ty;

/// Fold `e`, a constant expression, to its value.
///
/// # Errors
///
/// A form that is not constant (a variable, an address, a call, a field),
/// or an operation that faults in its type: overflow, division by zero,
/// a shift past the width.
pub(super) fn fold(e: &Expr, cx: &Scope<'_>) -> Result<ConstValue, String> {
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => width(&e.ty, cx)?
            .signed(*v)
            .ok_or_else(|| typed_literal(cx, &e.ty)),
        ExprKind::Lit(Lit::Hex(v)) => width(&e.ty, cx)?
            .unsigned(*v)
            .ok_or_else(|| typed_literal(cx, &e.ty)),
        ExprKind::Lit(Lit::Bool(b)) => Ok(ConstValue::Bool(*b)),
        ExprKind::Var(VarRef::Const(id)) => cx
            .const_value(*id)
            .ok_or_else(|| "a constant that did not fold".to_owned()),
        ExprKind::Var(_) => Err("a variable has no value at compile time".to_owned()),
        ExprKind::Vaddr(_) | ExprKind::Paddr(_) => {
            Err("a mapping's address is not a constant".to_owned())
        }
        ExprKind::Call(_) => Err("a call is not a constant".to_owned()),
        ExprKind::Ready(_) => Err("a ring's state is not a constant".to_owned()),
        ExprKind::Field { .. } => Err("a field is not a constant".to_owned()),
        ExprKind::Sizeof { size, .. } => width(&e.ty, cx)?
            .unsigned(*size)
            .ok_or_else(|| typed_literal(cx, &e.ty)),
        ExprKind::Cast { expr, ty } => {
            let v = fold(expr, cx)?;
            width(ty, cx)?
                .cast(v)
                .ok_or_else(|| format!("'{v}' does not convert to '{}'", cx.show(ty)))
        }
        ExprKind::Unary { op, operand } => {
            let v = fold(operand, cx)?;
            unary(*op, v, &operand.ty, cx)
        }
        ExprKind::Binary { op, lhs, rhs } => {
            let l = fold(lhs, cx)?;
            let r = fold(rhs, cx)?;
            binary(*op, l, r, &lhs.ty, cx)
        }
    }
}

/// Fold every maximal constant subexpression of `e` (one with an operator
/// over literals, constants and `sizeof`), reporting a fault at it;
/// whether none faulted.
pub(super) fn constants(e: &Expr, cx: &Scope<'_>, errors: &mut Vec<Diagnostic>) -> bool {
    if constant(e) {
        if !matches!(e.kind, ExprKind::Unary { .. } | ExprKind::Binary { .. }) {
            return true;
        }
        return match fold(e, cx) {
            Ok(_) => true,
            Err(m) => {
                cx.fail(errors, &m, &e.span);
                false
            }
        };
    }
    match &e.kind {
        ExprKind::Unary { operand, .. } | ExprKind::Cast { expr: operand, .. } => {
            constants(operand, cx, errors)
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            let l = constants(lhs, cx, errors);
            constants(rhs, cx, errors) && l
        }
        ExprKind::Field { base, .. } => constants(base, cx, errors),
        ExprKind::Call(call) => all_constants(&call.args, cx, errors),
        _ => true,
    }
}

/// [`constants`] over each of `es`, every one checked.
pub(super) fn all_constants(es: &[Expr], cx: &Scope<'_>, errors: &mut Vec<Diagnostic>) -> bool {
    // Every argument is checked.
    let faults = es.iter().filter(|e| !constants(e, cx, errors)).count();
    faults == 0
}

/// Whether `e` is built of literals, constants and `sizeof` alone.
fn constant(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(VarRef::Const(_)) | ExprKind::Sizeof { .. } => true,
        ExprKind::Unary { operand, .. } | ExprKind::Cast { expr: operand, .. } => constant(operand),
        ExprKind::Binary { lhs, rhs, .. } => constant(lhs) && constant(rhs),
        _ => false,
    }
}

/// The width of `ty`, which the typing gave an integer node.
fn width(ty: &Ty, cx: &Scope<'_>) -> Result<&'static dyn Width, String> {
    ty.width()
        .ok_or_else(|| format!("'{}' holds no integer", cx.show(ty)))
}

/// A literal the typing accepted for its type must enter it.
fn typed_literal(cx: &Scope<'_>, ty: &Ty) -> String {
    format!("a literal typed '{}' is out of its range", cx.show(ty))
}

fn unary(op: UnaryOp, v: ConstValue, ty: &Ty, cx: &Scope<'_>) -> Result<ConstValue, String> {
    match (op, v) {
        (UnaryOp::Not, ConstValue::Bool(b)) => Ok(ConstValue::Bool(!b)),
        (UnaryOp::Not, _) => Err(format!("'!' is not defined on {}", cx.show(ty))),
        (UnaryOp::Neg, v) => width(ty, cx)?
            .neg(v)
            .ok_or_else(|| format!("'-' overflows {}: -{v}", cx.show(ty))),
        (UnaryOp::BitNot, v) => width(ty, cx)?
            .not(v)
            .ok_or_else(|| format!("'~' is not defined on {}", cx.show(ty))),
    }
}

fn binary(
    op: BinaryOp,
    l: ConstValue,
    r: ConstValue,
    ty: &Ty,
    cx: &Scope<'_>,
) -> Result<ConstValue, String> {
    use BinaryOp as B;
    match (op, l, r) {
        (B::And, ConstValue::Bool(a), ConstValue::Bool(b)) => Ok(ConstValue::Bool(a && b)),
        (B::Or, ConstValue::Bool(a), ConstValue::Bool(b)) => Ok(ConstValue::Bool(a || b)),
        (B::Eq, ConstValue::Bool(a), ConstValue::Bool(b)) => Ok(ConstValue::Bool(a == b)),
        (B::Ne, ConstValue::Bool(a), ConstValue::Bool(b)) => Ok(ConstValue::Bool(a != b)),
        (op, l, r) if op.is_comparison() => width(ty, cx)?
            .compare(op, l, r)
            .map(ConstValue::Bool)
            .ok_or_else(|| format!("'{}' is not defined on {}", op.symbol(), cx.show(ty))),
        (B::Div | B::Mod, _, r) if r.is_zero() => Err("division by zero".to_owned()),
        (op, l, r) => width(ty, cx)?.binary(op, l, r).ok_or_else(|| {
            format!(
                "'{}' overflows {}: {l} {} {r}",
                op.symbol(),
                cx.show(ty),
                op.symbol()
            )
        }),
    }
}
