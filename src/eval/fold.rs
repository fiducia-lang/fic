//! Const folding for the data layer: the `.fis` constants folded before
//! `rast` exists (for `include/gen/types.h`, which the C imports are read
//! against), each in its declared type.
//!
//! A constant's value is a Rust integer of its own width ([`ConstValue`]),
//! and folding is strict: every literal enters the declared width by
//! `T::try_from`, a referenced constant must be of that width, and every
//! operation is Rust's checked one in it (`ty::width`), so `const X: uint8
//! = (200 + 100) - 100` overflows at the `+`, in `uint8`. A `bool`
//! constant's comparison folds its operands in the width of a constant
//! they name, `int` otherwise. `tast` folds the same constants again,
//! typed (`tast/fold.rs`); this copy exists only because the header is
//! written first.
//!
//! Pure functions over the AST; the pass that walks declarations with
//! them is `pass::const_eval`.

use std::collections::HashMap;
use std::fmt;

use derive_more::{From, TryInto};
use serde::Serialize;

use crate::ast::{ArraySize, BinaryOp, Expr, ExprKind, Lit, PrimitiveType, Type, UnaryOp};
use crate::ty::width::{width, Width};

/// The value of a constant: a Rust integer of the constant's own width
/// (`int8` is an `i8`, `uint`/`Address` a `u64`, `byte` a `u8`), or a
/// bool. Nothing is widened: a value only ever meets a value of its own
/// width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, From, TryInto)]
pub enum ConstValue {
    /// An `int8`.
    Int8(i8),
    /// An `int16`.
    Int16(i16),
    /// An `int32`.
    Int32(i32),
    /// An `int64`, which `int` is.
    Int64(i64),
    /// A `uint8`, which `byte` is.
    UInt8(u8),
    /// A `uint16`.
    UInt16(u16),
    /// A `uint32`.
    UInt32(u32),
    /// A `uint64`, which `uint` and `Address` are.
    UInt64(u64),
    /// A `bool`.
    Bool(bool),
}

impl ConstValue {
    /// The primitive type this is a value of.
    #[must_use]
    pub fn prim(self) -> PrimitiveType {
        match self {
            ConstValue::Int8(_) => PrimitiveType::Int8,
            ConstValue::Int16(_) => PrimitiveType::Int16,
            ConstValue::Int32(_) => PrimitiveType::Int32,
            ConstValue::Int64(_) => PrimitiveType::Int64,
            ConstValue::UInt8(_) => PrimitiveType::UInt8,
            ConstValue::UInt16(_) => PrimitiveType::UInt16,
            ConstValue::UInt32(_) => PrimitiveType::UInt32,
            ConstValue::UInt64(_) => PrimitiveType::UInt64,
            ConstValue::Bool(_) => PrimitiveType::Bool,
        }
    }

    /// The value as a count (an array length): a non-negative integer.
    #[must_use]
    pub fn count(self) -> Option<u64> {
        match self {
            ConstValue::Int8(v) => u64::try_from(v).ok(),
            ConstValue::Int16(v) => u64::try_from(v).ok(),
            ConstValue::Int32(v) => u64::try_from(v).ok(),
            ConstValue::Int64(v) => u64::try_from(v).ok(),
            ConstValue::UInt8(v) => Some(u64::from(v)),
            ConstValue::UInt16(v) => Some(u64::from(v)),
            ConstValue::UInt32(v) => Some(u64::from(v)),
            ConstValue::UInt64(v) => Some(v),
            ConstValue::Bool(_) => None,
        }
    }

    /// Whether this is the integer zero.
    #[must_use]
    pub fn is_zero(self) -> bool {
        matches!(
            self,
            ConstValue::Int8(0)
                | ConstValue::Int16(0)
                | ConstValue::Int32(0)
                | ConstValue::Int64(0)
                | ConstValue::UInt8(0)
                | ConstValue::UInt16(0)
                | ConstValue::UInt32(0)
                | ConstValue::UInt64(0)
        )
    }
}

impl fmt::Display for ConstValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstValue::Int8(v) => v.fmt(f),
            ConstValue::Int16(v) => v.fmt(f),
            ConstValue::Int32(v) => v.fmt(f),
            ConstValue::Int64(v) => v.fmt(f),
            ConstValue::UInt8(v) => v.fmt(f),
            ConstValue::UInt16(v) => v.fmt(f),
            ConstValue::UInt32(v) => v.fmt(f),
            ConstValue::UInt64(v) => v.fmt(f),
            ConstValue::Bool(v) => v.fmt(f),
        }
    }
}

/// Fold a const-position expression to a value of the declared type `ty`.
///
/// `consts` holds previously folded constants (declaration order — forward
/// references are errors). `struct_size` resolves `sizeof` for named struct
/// types; primitive sizes come from [`Type`] itself.
///
/// # Errors
///
/// A literal out of the type's range, a constant of another type, an
/// operation that faults in the type (overflow, division by zero, a shift
/// past the width), a form that is not constant.
#[allow(clippy::implicit_hasher)]
pub fn fold_const(
    expr: &Expr,
    ty: PrimitiveType,
    consts: &HashMap<String, ConstValue>,
    struct_size: &dyn Fn(&str) -> Option<u64>,
) -> Result<ConstValue, String> {
    let cx = Fold {
        consts,
        struct_size,
    };
    match width(ty) {
        Some(w) => cx.in_width(expr, w, &ty.to_string()),
        None => cx.bool(expr),
    }
}

/// The tables a fold reads.
struct Fold<'a> {
    consts: &'a HashMap<String, ConstValue>,
    struct_size: &'a dyn Fn(&str) -> Option<u64>,
}

impl Fold<'_> {
    /// `expr` as a value of the width `w`, spelled `shown` in a diagnostic.
    fn in_width(&self, expr: &Expr, w: &dyn Width, shown: &str) -> Result<ConstValue, String> {
        let out_of_range = |v: &dyn fmt::Display| {
            let (lo, hi) = w.bounds();
            format!("value {v} is out of range for {shown} ({lo}..={hi})")
        };
        match &expr.kind {
            ExprKind::Lit(Lit::Int(v)) => w.signed(*v).ok_or_else(|| out_of_range(v)),
            ExprKind::Lit(Lit::Hex(v)) => w.unsigned(*v).ok_or_else(|| out_of_range(v)),
            ExprKind::Lit(Lit::Bool(b)) => {
                Err(format!("value {b} does not match declared type '{shown}'"))
            }
            ExprKind::Var(name) => {
                let v = self.var(name)?;
                if w.holds(v) {
                    Ok(v)
                } else {
                    Err(format!(
                        "'{name}' has type '{}', expected '{shown}'",
                        v.prim()
                    ))
                }
            }
            ExprKind::Sizeof(ty) => {
                let n = sizeof(ty, self.consts, self.struct_size)?;
                w.unsigned(n).ok_or_else(|| out_of_range(&n))
            }
            // `-128` is one literal: its value enters the width negated.
            ExprKind::Unary {
                op: UnaryOp::Neg,
                operand,
            } if matches!(operand.kind, ExprKind::Lit(Lit::Int(_) | Lit::Hex(_))) => {
                let v = match &operand.kind {
                    ExprKind::Lit(Lit::Int(v)) => v.checked_neg(),
                    ExprKind::Lit(Lit::Hex(v)) => i64::try_from(*v).ok().and_then(i64::checked_neg),
                    _ => unreachable!("a literal"),
                };
                v.and_then(|v| w.signed(v))
                    .ok_or_else(|| out_of_range(&format!("-{}", literal(operand))))
            }
            ExprKind::Unary { op, operand } => {
                let v = self.in_width(operand, w, shown)?;
                match op {
                    UnaryOp::Neg => w
                        .neg(v)
                        .ok_or_else(|| format!("'-' overflows {shown}: -{v}")),
                    UnaryOp::BitNot => w
                        .not(v)
                        .ok_or_else(|| format!("'~' is not defined on {shown}")),
                    UnaryOp::Not => Err(format!("'!' is not defined on {shown}")),
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                if op.is_logical() || op.is_comparison() {
                    return Err(format!("'{}' gives a bool, not a {shown}", op.symbol()));
                }
                let l = self.in_width(lhs, w, shown)?;
                let r = self.in_width(rhs, w, shown)?;
                if matches!(op, BinaryOp::Div | BinaryOp::Mod) && r.is_zero() {
                    return Err("division by zero in const expression".to_owned());
                }
                w.binary(*op, l, r).ok_or_else(|| {
                    format!(
                        "'{}' overflows {shown}: {l} {} {r}",
                        op.symbol(),
                        op.symbol()
                    )
                })
            }
            ExprKind::Call(_) => {
                Err("function calls are not allowed in const expressions".to_owned())
            }
            ExprKind::Field { .. } => {
                Err("field access is not allowed in const expressions".to_owned())
            }
        }
    }

    /// `expr` as a bool: a literal, a bool constant, `!`, `&&`/`||`, or a
    /// comparison whose operands fold in the width of a constant they
    /// name, `int` otherwise.
    fn bool(&self, expr: &Expr) -> Result<ConstValue, String> {
        match &expr.kind {
            ExprKind::Lit(Lit::Bool(b)) => Ok(ConstValue::Bool(*b)),
            ExprKind::Lit(Lit::Int(v)) => Err(format!(
                "integer value {v} does not match declared type 'bool'"
            )),
            ExprKind::Lit(Lit::Hex(v)) => Err(format!(
                "integer value {v:#x} does not match declared type 'bool'"
            )),
            ExprKind::Var(name) => match self.var(name)? {
                v @ ConstValue::Bool(_) => Ok(v),
                v => Err(format!("'{name}' has type '{}', expected 'bool'", v.prim())),
            },
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let ConstValue::Bool(b) = self.bool(operand)? else {
                    unreachable!("a bool")
                };
                Ok(ConstValue::Bool(!b))
            }
            ExprKind::Binary { op, lhs, rhs } if op.is_logical() => {
                let (ConstValue::Bool(a), ConstValue::Bool(b)) = (self.bool(lhs)?, self.bool(rhs)?)
                else {
                    unreachable!("bools")
                };
                Ok(ConstValue::Bool(match op {
                    BinaryOp::And => a && b,
                    _ => a || b,
                }))
            }
            ExprKind::Binary { op, lhs, rhs } if op.is_comparison() => {
                let p = self
                    .named_prim(lhs)
                    .or_else(|| self.named_prim(rhs))
                    .unwrap_or(PrimitiveType::Int64);
                let Some(w) = width(p) else {
                    return Err(format!("'{}' is not defined on bool", op.symbol()));
                };
                let shown = p.to_string();
                let l = self.in_width(lhs, w, &shown)?;
                let r = self.in_width(rhs, w, &shown)?;
                w.compare(*op, l, r)
                    .map(ConstValue::Bool)
                    .ok_or_else(|| format!("'{}' is not defined on {shown}", op.symbol()))
            }
            _ => Err("the value does not match declared type 'bool'".to_owned()),
        }
    }

    /// The value of the constant `name`.
    fn var(&self, name: &str) -> Result<ConstValue, String> {
        self.consts.get(name).copied().ok_or_else(|| {
            format!(
                "'{name}' is not a declared constant (constants may only \
                 reference constants declared before them)"
            )
        })
    }

    /// The type of the constant `e` names, if it names one.
    fn named_prim(&self, e: &Expr) -> Option<PrimitiveType> {
        match &e.kind {
            ExprKind::Var(name) => Some(self.consts.get(name)?.prim()),
            _ => None,
        }
    }
}

/// A literal as written, for a diagnostic.
fn literal(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => v.to_string(),
        ExprKind::Lit(Lit::Hex(v)) => format!("{v:#x}"),
        _ => "?".to_owned(),
    }
}

/// `sizeof(T)` over a resolved type, including fixed-size arrays
/// (`sizeof(T[N]) = N * sizeof(T)`).
///
/// # Errors
///
/// A primitive with no fixed width, an unknown struct, an array length
/// that does not resolve or a size that overflows.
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
///
/// # Errors
///
/// A const that is a bool, not a count, or not yet declared.
#[allow(clippy::implicit_hasher)]
pub fn array_len(size: &ArraySize, consts: &HashMap<String, ConstValue>) -> Result<u64, String> {
    match size {
        ArraySize::Lit(n) => Ok(*n),
        ArraySize::Named(name) => match consts.get(name) {
            Some(ConstValue::Bool(_)) => {
                Err(format!("array length '{name}' is a bool, not an integer"))
            }
            Some(v) => v
                .count()
                .ok_or_else(|| format!("array length '{name}' is not a count ({v})")),
            None => Err(format!(
                "array length '{name}' is not a declared constant (declare it before the array)"
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(
        src: &str,
        ty: PrimitiveType,
        consts: &HashMap<String, ConstValue>,
    ) -> Result<ConstValue, String> {
        let mut input = winnow::stream::LocatingSlice::new(src);
        let expr = crate::parser::expr::parse(&mut input).expect("parse");
        fold_const(&expr, ty, consts, &|name| (name == "Packet").then_some(8))
    }

    #[test]
    fn literals_and_arithmetic_fold_in_the_declared_type() {
        use PrimitiveType as P;
        let env = HashMap::new();
        assert_eq!(fold("64", P::Int, &env), Ok(ConstValue::Int64(64)));
        assert_eq!(
            fold("0x10 + 2 * 8", P::UInt8, &env),
            Ok(ConstValue::UInt8(32))
        );
        // Grouping parens are deliberately not in the grammar (#178);
        // precedence covers the usual cases.
        assert_eq!(fold("1 << 4", P::UInt16, &env), Ok(ConstValue::UInt16(16)));
        assert_eq!(fold("-16", P::Int8, &env), Ok(ConstValue::Int8(-16)));
        assert_eq!(fold("-128", P::Int8, &env), Ok(ConstValue::Int8(-128)));
        assert_eq!(
            fold("0xFF & ~0x0F", P::UInt8, &env),
            Ok(ConstValue::UInt8(0xF0))
        );
        assert_eq!(
            fold("0xFFFF_FFFF_FFFF_FFFF", P::UInt, &env),
            Ok(ConstValue::UInt64(u64::MAX))
        );
    }

    #[test]
    fn a_value_must_fit_and_an_operation_must_not_overflow() {
        use PrimitiveType as P;
        let env = HashMap::new();
        assert_eq!(
            fold("300", P::UInt8, &env),
            Err("value 300 is out of range for uint8 (0..=255)".to_owned())
        );
        assert_eq!(
            fold("-129", P::Int8, &env),
            Err("value -129 is out of range for int8 (-128..=127)".to_owned())
        );
        assert_eq!(
            fold("-1", P::UInt, &env),
            Err("value -1 is out of range for uint (0..=18446744073709551615)".to_owned())
        );
        assert_eq!(
            fold("200 + 100 - 100", P::UInt8, &env),
            Err("'+' overflows uint8: 200 + 100".to_owned())
        );
        assert_eq!(
            fold("1 << 9", P::UInt8, &env),
            Err("'<<' overflows uint8: 1 << 9".to_owned())
        );
        assert!(fold("4 / 0", P::Int, &env)
            .unwrap_err()
            .contains("division by zero"));
    }

    #[test]
    fn const_references_must_be_of_the_declared_type() {
        let mut env = HashMap::new();
        env.insert("RBD_COUNT".to_string(), ConstValue::UInt64(64));
        assert_eq!(
            fold("RBD_COUNT * sizeof(Packet)", PrimitiveType::UInt, &env),
            Ok(ConstValue::UInt64(512))
        );
        assert_eq!(
            fold("RBD_COUNT * 2", PrimitiveType::Int, &env),
            Err("'RBD_COUNT' has type 'uint64', expected 'int'".to_owned())
        );
    }

    #[test]
    fn sizeof_primitive_and_struct() {
        let env = HashMap::new();
        assert_eq!(
            fold("sizeof(uint32)", PrimitiveType::UInt, &env),
            Ok(ConstValue::UInt64(4))
        );
        assert_eq!(
            fold("sizeof(Packet)", PrimitiveType::UInt8, &env),
            Ok(ConstValue::UInt8(8))
        );
        assert!(fold("sizeof(Unknown)", PrimitiveType::UInt, &env)
            .unwrap_err()
            .contains("unknown struct"));
    }

    #[test]
    fn booleans_and_comparisons() {
        let mut env = HashMap::new();
        env.insert("N".to_string(), ConstValue::UInt8(4));
        let b = PrimitiveType::Bool;
        assert_eq!(fold("true && !false", b, &env), Ok(ConstValue::Bool(true)));
        assert_eq!(fold("3 < 4 || false", b, &env), Ok(ConstValue::Bool(true)));
        // The operands take the width of the constant they name.
        assert_eq!(fold("N < 5", b, &env), Ok(ConstValue::Bool(true)));
        assert!(fold("N < 300", b, &env)
            .unwrap_err()
            .contains("out of range for uint8"));
        assert!(fold("42", b, &env)
            .unwrap_err()
            .contains("does not match declared type 'bool'"));
        assert!(fold("true", PrimitiveType::Int, &env)
            .unwrap_err()
            .contains("does not match declared type 'int'"));
    }

    #[test]
    fn rejected_forms() {
        let env = HashMap::new();
        assert!(fold("x + 1", PrimitiveType::Int, &env)
            .unwrap_err()
            .contains("not a declared constant"));
        assert!(fold("eth.read()", PrimitiveType::Int, &env)
            .unwrap_err()
            .contains("function calls are not allowed"));
    }
}
