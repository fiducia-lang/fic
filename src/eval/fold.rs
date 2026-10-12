//! Const folding — the compile-time subset of expression evaluation.
//!
//! Folds `const` declarations from the `.fis` data layer (#69) before any
//! lowering, rustc-style. The subset covers literals, references to other
//! (already-folded) constants, `sizeof(T)` over resolved types, and
//! unary/binary integer arithmetic, bitwise, shift, comparison, and logical
//! operators. Calls, runtime variables, and field access are rejected in
//! const position.
//!
//! Pure functions over an expression — the evaluation *library*, over the
//! AST's (`fold_const`, for the data layer written before `rast` exists)
//! and over `rast`'s (`fold_resolved`, for `tast`). The passes that walk
//! declarations with it are `pass::const_eval` and `tast`; this module
//! holds no pass logic and nothing runtime (no stores, buffers, or FFI
//! calls).

use std::collections::HashMap;

use serde::Serialize;

use crate::ast::{ArraySize, BinaryOp, Expr, ExprKind, Lit, Type, UnaryOp};
use crate::rast::{self, ConstId, TypeRef, VarRef};

/// A folded constant value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConstValue {
    /// Integer-valued (covers all int/uint widths, `Address`, `Byte`).
    Int(i64),
    /// Boolean-valued.
    Bool(bool),
}

/// Fold a const-position expression to a value.
///
/// `consts` holds previously folded constants (declaration order — forward
/// references are errors). `struct_size` resolves `sizeof` for named struct
/// types; primitive sizes come from [`Type`] itself.
#[allow(clippy::implicit_hasher)]
pub fn fold_const(
    expr: &Expr,
    consts: &HashMap<String, ConstValue>,
    struct_size: &dyn Fn(&str) -> Option<u64>,
) -> Result<ConstValue, String> {
    use ConstValue::{Bool, Int};
    match &expr.kind {
        ExprKind::Lit(Lit::Int(v)) => Ok(Int(*v)),
        #[allow(clippy::cast_possible_wrap)]
        ExprKind::Lit(Lit::Hex(v)) => Ok(Int(*v as i64)),
        ExprKind::Lit(Lit::Bool(b)) => Ok(Bool(*b)),

        ExprKind::Var(name) => consts.get(name).copied().ok_or_else(|| {
            format!(
                "'{name}' is not a declared constant (constants may only \
                 reference constants declared before them)"
            )
        }),

        ExprKind::Sizeof(ty) => sizeof(ty, consts, struct_size).map(|n| {
            #[allow(clippy::cast_possible_wrap)]
            Int(n as i64)
        }),

        ExprKind::Unary { op, operand } => {
            fold_unary(*op, fold_const(operand, consts, struct_size)?)
        }

        ExprKind::Binary { op, lhs, rhs } => {
            let l = fold_const(lhs, consts, struct_size)?;
            let r = fold_const(rhs, consts, struct_size)?;
            fold_binary(*op, l, r)
        }

        ExprKind::Call(_) => Err("function calls are not allowed in const expressions".to_string()),
        ExprKind::Field { .. } => {
            Err("field access is not allowed in const expressions".to_string())
        }
    }
}

/// Fold a resolved const-position expression to a value. `var` gives an
/// earlier constant's value, or why there is none; `sizeof` the size of a
/// resolved type.
///
/// # Errors
///
/// A form outside the const subset, a reference that `var` rejects, an
/// operator undefined on its operands, overflow, or a `sizeof` that does
/// not resolve.
pub fn fold_resolved(
    expr: &rast::Expr,
    var: &dyn Fn(ConstId) -> Result<ConstValue, String>,
    sizeof: &dyn Fn(&TypeRef) -> Result<u64, String>,
) -> Result<ConstValue, String> {
    use rast::ExprKind as K;
    use ConstValue::{Bool, Int};
    match &expr.kind {
        K::Lit(Lit::Int(v)) => Ok(Int(*v)),
        #[allow(clippy::cast_possible_wrap)]
        K::Lit(Lit::Hex(v)) => Ok(Int(*v as i64)),
        K::Lit(Lit::Bool(b)) => Ok(Bool(*b)),
        K::Var(VarRef::Const(id)) => var(*id),
        K::Var(_) => Err("a variable is not allowed in const expressions".to_string()),
        K::Vaddr(_) | K::Paddr(_) => {
            Err("a mapping's address is not allowed in const expressions".to_string())
        }
        K::Sizeof(ty) => sizeof(ty).map(|n| {
            #[allow(clippy::cast_possible_wrap)]
            Int(n as i64)
        }),
        K::Unary { op, operand } => fold_unary(*op, fold_resolved(operand, var, sizeof)?),
        K::Binary { op, lhs, rhs } => fold_binary(
            *op,
            fold_resolved(lhs, var, sizeof)?,
            fold_resolved(rhs, var, sizeof)?,
        ),
        K::Call { .. } => Err("function calls are not allowed in const expressions".to_string()),
        K::Field { .. } => Err("field access is not allowed in const expressions".to_string()),
    }
}

/// `sizeof(T)` over a resolved type, including fixed-size arrays
/// (`sizeof(T[N]) = N * sizeof(T)`).
#[allow(clippy::implicit_hasher)]
pub fn sizeof(
    ty: &Type,
    consts: &HashMap<String, ConstValue>,
    struct_size: &dyn Fn(&str) -> Option<u64>,
) -> Result<u64, String> {
    match ty {
        Type::Primitive(p) => p
            .size_bytes()
            .map(|n| n as u64)
            .ok_or_else(|| format!("sizeof({p}) is not defined (arbitrary-width type)")),
        Type::Struct(name) => {
            struct_size(name).ok_or_else(|| format!("unknown struct type '{name}' in sizeof"))
        }
        Type::Array { elem, size } => {
            let len = array_len(size, consts)?;
            let elem = sizeof(elem, consts, struct_size)?;
            len.checked_mul(elem)
                .ok_or_else(|| "array size overflow".to_string())
        }
    }
}

/// Resolve a fixed-size array length to a concrete element count: an integer
/// literal, or a declared non-negative integer `const`.
#[allow(clippy::implicit_hasher)]
pub fn array_len(size: &ArraySize, consts: &HashMap<String, ConstValue>) -> Result<u64, String> {
    match size {
        ArraySize::Lit(n) => Ok(*n),
        ArraySize::Named(name) => match consts.get(name) {
            #[allow(clippy::cast_sign_loss)]
            Some(ConstValue::Int(v)) if *v >= 0 => Ok(*v as u64),
            Some(ConstValue::Int(v)) => Err(format!("array length '{name}' is negative ({v})")),
            Some(ConstValue::Bool(_)) => {
                Err(format!("array length '{name}' is a bool, not an integer"))
            }
            None => Err(format!(
                "array length '{name}' is not a declared constant (declare it before the array)"
            )),
        },
    }
}

fn fold_unary(op: UnaryOp, v: ConstValue) -> Result<ConstValue, String> {
    use ConstValue::{Bool, Int};
    match (op, v) {
        (UnaryOp::Neg, Int(n)) => Ok(Int(-n)),
        (UnaryOp::BitNot, Int(n)) => Ok(Int(!n)),
        (UnaryOp::Not, Bool(b)) => Ok(Bool(!b)),
        _ => Err(format!("unary {op:?} is not defined for {v:?}")),
    }
}

pub(crate) fn fold_binary(
    op: BinaryOp,
    l: ConstValue,
    r: ConstValue,
) -> Result<ConstValue, String> {
    use BinaryOp::{
        Add, And, BitAnd, BitOr, BitXor, Div, Eq, Ge, Gt, Le, Lt, Mod, Mul, Ne, Or, Shl, Shr, Sub,
    };
    use ConstValue::{Bool, Int};
    match (op, l, r) {
        (Add, Int(a), Int(b)) => a.checked_add(b).map(Int).ok_or_else(overflow),
        (Sub, Int(a), Int(b)) => a.checked_sub(b).map(Int).ok_or_else(overflow),
        (Mul, Int(a), Int(b)) => a.checked_mul(b).map(Int).ok_or_else(overflow),
        (Div, Int(a), Int(b)) => a.checked_div(b).map(Int).ok_or_else(|| div_zero(b)),
        (Mod, Int(a), Int(b)) => a.checked_rem(b).map(Int).ok_or_else(|| div_zero(b)),
        (BitAnd, Int(a), Int(b)) => Ok(Int(a & b)),
        (BitOr, Int(a), Int(b)) => Ok(Int(a | b)),
        (BitXor, Int(a), Int(b)) => Ok(Int(a ^ b)),
        (Shl, Int(a), Int(b)) => u32::try_from(b)
            .ok()
            .and_then(|s| a.checked_shl(s))
            .map(Int)
            .ok_or_else(|| format!("shift amount {b} out of range")),
        (Shr, Int(a), Int(b)) => u32::try_from(b)
            .ok()
            .and_then(|s| a.checked_shr(s))
            .map(Int)
            .ok_or_else(|| format!("shift amount {b} out of range")),
        (Eq, a, b) => Ok(Bool(a == b)),
        (Ne, a, b) => Ok(Bool(a != b)),
        (Lt, Int(a), Int(b)) => Ok(Bool(a < b)),
        (Le, Int(a), Int(b)) => Ok(Bool(a <= b)),
        (Gt, Int(a), Int(b)) => Ok(Bool(a > b)),
        (Ge, Int(a), Int(b)) => Ok(Bool(a >= b)),
        (And, Bool(a), Bool(b)) => Ok(Bool(a && b)),
        (Or, Bool(a), Bool(b)) => Ok(Bool(a || b)),
        _ => Err(format!("binary {op:?} is not defined for {l:?} and {r:?}")),
    }
}

fn overflow() -> String {
    "arithmetic overflow in const expression".to_string()
}

fn div_zero(b: i64) -> String {
    if b == 0 {
        "division by zero in const expression".to_string()
    } else {
        "arithmetic overflow in const expression".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(src: &str, consts: &HashMap<String, ConstValue>) -> Result<ConstValue, String> {
        let mut input = winnow::stream::LocatingSlice::new(src);
        let expr = crate::parser::expr::parse(&mut input).expect("parse");
        fold_const(&expr, consts, &|name| (name == "Packet").then_some(8))
    }

    #[test]
    fn literals_and_arithmetic() {
        let env = HashMap::new();
        assert_eq!(fold("64", &env), Ok(ConstValue::Int(64)));
        assert_eq!(fold("0x10 + 2 * 8", &env), Ok(ConstValue::Int(32)));
        // Grouping parens are deliberately not in the grammar (#178);
        // precedence covers the usual cases.
        assert_eq!(fold("1 << 4", &env), Ok(ConstValue::Int(16)));
        assert_eq!(fold("-16", &env), Ok(ConstValue::Int(-16)));
        assert_eq!(fold("0xFF & ~0x0F", &env), Ok(ConstValue::Int(0xF0)));
    }

    #[test]
    fn const_references() {
        let mut env = HashMap::new();
        env.insert("RBD_COUNT".to_string(), ConstValue::Int(64));
        assert_eq!(
            fold("RBD_COUNT * sizeof(Packet)", &env),
            Ok(ConstValue::Int(512))
        );
    }

    #[test]
    fn sizeof_primitive_and_struct() {
        let env = HashMap::new();
        assert_eq!(fold("sizeof(uint32)", &env), Ok(ConstValue::Int(4)));
        assert_eq!(fold("sizeof(Packet)", &env), Ok(ConstValue::Int(8)));
        assert!(fold("sizeof(Unknown)", &env)
            .unwrap_err()
            .contains("unknown struct"));
    }

    #[test]
    fn booleans_and_comparisons() {
        let env = HashMap::new();
        assert_eq!(fold("true && !false", &env), Ok(ConstValue::Bool(true)));
        assert_eq!(fold("3 < 4 || false", &env), Ok(ConstValue::Bool(true)));
    }

    #[test]
    fn rejected_forms() {
        let env = HashMap::new();
        assert!(fold("x + 1", &env)
            .unwrap_err()
            .contains("not a declared constant"));
        assert!(fold("eth.read()", &env)
            .unwrap_err()
            .contains("function calls are not allowed"));
        assert!(fold("4 / 0", &env)
            .unwrap_err()
            .contains("division by zero"));
    }
}
