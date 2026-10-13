//! Folding a typed constant expression in its type.
//!
//! Every operation is Rust's own checked arithmetic in the node's type:
//! `uint8 + uint8` is `u8::checked_add`, so `(200 + 100) - 100` overflows
//! at the `+`, in `uint8`, as it does in Rust. The `i128` a value travels
//! in between operations is a representation, never a cast: each operand
//! converts into the node's type without loss (it was typed into it) and
//! the result converts back. A `const`'s whole value folds this way, and
//! so does every constant subexpression of a body ([`constants`]), so an
//! overflow a program writes down is a compile error, never a backend's.

use std::marker::PhantomData;

use num_traits::{
    CheckedAdd, CheckedDiv, CheckedMul, CheckedNeg, CheckedRem, CheckedShl, CheckedShr, CheckedSub,
    PrimInt,
};

use crate::ast::{BinaryOp, Lit, PrimitiveType, UnaryOp};
use crate::error::Diagnostic;
use crate::eval::fold::ConstValue;
use crate::rast::VarRef;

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
    use ConstValue::{Bool, Int};
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => Ok(Int(i128::from(*v))),
        ExprKind::Lit(Lit::Hex(v)) => Ok(Int(i128::from(*v))),
        ExprKind::Lit(Lit::Bool(b)) => Ok(Bool(*b)),
        ExprKind::Var(VarRef::Const(id)) => cx
            .const_value(*id)
            .ok_or_else(|| "a constant that did not fold".to_owned()),
        ExprKind::Var(_) => Err("a variable has no value at compile time".to_owned()),
        ExprKind::Vaddr(_) | ExprKind::Paddr(_) => {
            Err("a mapping's address is not a constant".to_owned())
        }
        ExprKind::Call(_) => Err("a call is not a constant".to_owned()),
        ExprKind::Field { .. } => Err("a field is not a constant".to_owned()),
        ExprKind::Sizeof { size, .. } => Ok(Int(i128::from(*size))),
        // `-128` is one literal to the typing (`ops::unary`); fold it so.
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } if matches!(operand.kind, ExprKind::Lit(Lit::Int(_) | Lit::Hex(_))) => {
            let ConstValue::Int(v) = fold(operand, cx)? else {
                unreachable!("an integer literal")
            };
            Ok(Int(-v))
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
        ExprKind::Unary { operand, .. } => constants(operand, cx, errors),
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
    // Every argument is checked, so no short-circuiting `all`.
    let faults = es.iter().filter(|e| !constants(e, cx, errors)).count();
    faults == 0
}

/// Whether `e` is built of literals, constants and `sizeof` alone.
fn constant(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lit(_) | ExprKind::Var(VarRef::Const(_)) | ExprKind::Sizeof { .. } => true,
        ExprKind::Unary { operand, .. } => constant(operand),
        ExprKind::Binary { lhs, rhs, .. } => constant(lhs) && constant(rhs),
        _ => false,
    }
}

fn unary(op: UnaryOp, v: ConstValue, ty: &Ty, cx: &Scope<'_>) -> Result<ConstValue, String> {
    use ConstValue::{Bool, Int};
    match (op, v) {
        (UnaryOp::Not, Bool(b)) => Ok(Bool(!b)),
        (UnaryOp::Neg, Int(n)) => in_type(ty, |w| w.neg(n))
            .map(Int)
            .ok_or_else(|| format!("'-' overflows {}: -{n}", cx.show(ty))),
        (UnaryOp::BitNot, Int(n)) => in_type(ty, |w| w.not(n))
            .map(Int)
            .ok_or_else(|| format!("'~' is not defined on {}", cx.show(ty))),
        _ => Err(format!(
            "'{}' is not defined on {}",
            op.symbol(),
            cx.show(ty)
        )),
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
    use ConstValue::{Bool, Int};
    match (op, l, r) {
        (B::And, Bool(a), Bool(b)) => Ok(Bool(a && b)),
        (B::Or, Bool(a), Bool(b)) => Ok(Bool(a || b)),
        (B::Eq, a, b) => Ok(Bool(a == b)),
        (B::Ne, a, b) => Ok(Bool(a != b)),
        (B::Lt, Int(a), Int(b)) => Ok(Bool(a < b)),
        (B::Le, Int(a), Int(b)) => Ok(Bool(a <= b)),
        (B::Gt, Int(a), Int(b)) => Ok(Bool(a > b)),
        (B::Ge, Int(a), Int(b)) => Ok(Bool(a >= b)),
        (B::Div | B::Mod, Int(_), Int(0)) => Err("division by zero".to_owned()),
        (B::Shl | B::Shr, Int(_), Int(b)) if !(0..128).contains(&b) => Err(format!(
            "shift amount {b} is out of range for {}",
            cx.show(ty)
        )),
        (op, Int(a), Int(b)) => in_type(ty, |w| w.binary(op, a, b)).map(Int).ok_or_else(|| {
            format!(
                "'{}' overflows {}: {a} {} {b}",
                op.symbol(),
                cx.show(ty),
                op.symbol()
            )
        }),
        _ => Err(format!(
            "'{}' is not defined on {}",
            op.symbol(),
            cx.show(ty)
        )),
    }
}

/// Run `f` in the Rust type of `ty`: the width every operation checks in.
fn in_type(ty: &Ty, f: impl FnOnce(&dyn Width) -> Option<i128>) -> Option<i128> {
    use PrimitiveType as P;
    let width: &dyn Width = match ty {
        Ty::Prim(P::Int8) => &In::<i8>(PhantomData),
        Ty::Prim(P::Int16) => &In::<i16>(PhantomData),
        Ty::Prim(P::Int32) => &In::<i32>(PhantomData),
        Ty::Prim(P::Int | P::Int64) => &In::<i64>(PhantomData),
        Ty::Prim(P::UInt8 | P::Byte) => &In::<u8>(PhantomData),
        Ty::Prim(P::UInt16) => &In::<u16>(PhantomData),
        Ty::Prim(P::UInt32) => &In::<u32>(PhantomData),
        Ty::Prim(P::UInt | P::UInt64 | P::Address) | Ty::Addr(_) => &In::<u64>(PhantomData),
        Ty::Prim(P::Bool) | Ty::Struct(_) | Ty::Array { .. } => return None,
    };
    f(width)
}

/// Checked arithmetic in one Rust integer type.
trait Width {
    fn binary(&self, op: BinaryOp, a: i128, b: i128) -> Option<i128>;
    fn neg(&self, a: i128) -> Option<i128>;
    fn not(&self, a: i128) -> Option<i128>;
}

/// The integer type `T`.
struct In<T>(PhantomData<T>);

impl<T> Width for In<T>
where
    T: PrimInt
        + CheckedAdd
        + CheckedSub
        + CheckedMul
        + CheckedDiv
        + CheckedRem
        + CheckedShl
        + CheckedShr
        + CheckedNeg
        + TryFrom<i128>
        + Into<i128>,
{
    fn binary(&self, op: BinaryOp, a: i128, b: i128) -> Option<i128> {
        use BinaryOp as B;
        let a = T::try_from(a).ok()?;
        let v = match op {
            B::Shl | B::Shr => {
                let s = u32::try_from(b).ok()?;
                if op == B::Shl {
                    a.checked_shl(s)?
                } else {
                    a.checked_shr(s)?
                }
            }
            _ => {
                let b = T::try_from(b).ok()?;
                match op {
                    B::Add => a.checked_add(&b)?,
                    B::Sub => a.checked_sub(&b)?,
                    B::Mul => a.checked_mul(&b)?,
                    B::Div => a.checked_div(&b)?,
                    B::Mod => a.checked_rem(&b)?,
                    B::BitAnd => a & b,
                    B::BitOr => a | b,
                    B::BitXor => a ^ b,
                    _ => return None,
                }
            }
        };
        Some(v.into())
    }

    fn neg(&self, a: i128) -> Option<i128> {
        T::try_from(a).ok()?.checked_neg().map(Into::into)
    }

    fn not(&self, a: i128) -> Option<i128> {
        Some((!T::try_from(a).ok()?).into())
    }
}
