//! The Rust integer type of a fic width: where a constant's value lives,
//! is checked and is computed. `int8` is `i8`, `uint32` is `u32`, `uint`
//! and `Address` are `u64`, `byte` is `u8`. A literal enters a width by
//! `T::try_from` (out of range when that fails, with `T::MIN..=T::MAX` for
//! the message) and every operation is Rust's own checked one in that
//! type, so nothing is widened, cast or re-implemented: `uint8 + uint8`
//! is `u8::checked_add`.

use std::fmt::Display;
use std::marker::PhantomData;

use num_traits::{
    CheckedAdd, CheckedDiv, CheckedMul, CheckedNeg, CheckedRem, CheckedShl, CheckedShr, CheckedSub,
    PrimInt,
};

use crate::ast::{BinaryOp, PrimitiveType};
use crate::eval::fold::ConstValue;

/// The Rust integer type of a fic primitive; `None` for `bool`, which
/// holds no integer.
#[must_use]
pub fn width(p: PrimitiveType) -> Option<&'static dyn Width> {
    use PrimitiveType as P;
    Some(match p {
        P::Int8 => &In::<i8>(PhantomData),
        P::Int16 => &In::<i16>(PhantomData),
        P::Int32 => &In::<i32>(PhantomData),
        P::Int | P::Int64 => &In::<i64>(PhantomData),
        P::UInt8 | P::Byte => &In::<u8>(PhantomData),
        P::UInt16 => &In::<u16>(PhantomData),
        P::UInt32 => &In::<u32>(PhantomData),
        P::UInt | P::UInt64 | P::Address => &In::<u64>(PhantomData),
        P::Bool => return None,
    })
}

/// One fic width's Rust integer type, as a value enters it and computes
/// in it. A value of another width is never accepted: strict typing is
/// the caller's, and these are `None` for a mismatch.
pub trait Width {
    /// A signed value (a decimal literal) in this width; `None` when it
    /// does not fit.
    fn signed(&self, v: i64) -> Option<ConstValue>;
    /// An unsigned value (a hex literal, a size) in this width; `None`
    /// when it does not fit.
    fn unsigned(&self, v: u64) -> Option<ConstValue>;
    /// Whether `v` is a value of this width.
    fn holds(&self, v: ConstValue) -> bool;
    /// `T::MIN` and `T::MAX`, for a diagnostic.
    fn bounds(&self) -> (String, String);
    /// `a op b` for an arithmetic, bitwise or shift operator, checked;
    /// `None` on overflow, a shift past the width, division by zero, an
    /// operator of another kind, or an operand of another width.
    fn binary(&self, op: BinaryOp, a: ConstValue, b: ConstValue) -> Option<ConstValue>;
    /// `a op b` for a comparison; `None` for an operand of another width.
    fn compare(&self, op: BinaryOp, a: ConstValue, b: ConstValue) -> Option<bool>;
    /// `-a`, checked.
    fn neg(&self, a: ConstValue) -> Option<ConstValue>;
    /// `~a`.
    fn not(&self, a: ConstValue) -> Option<ConstValue>;
}

/// The integer type `T`.
struct In<T>(PhantomData<T>);

/// A Rust integer type that is a fic width: how it wraps into and out of
/// a [`ConstValue`].
trait Scalar:
    PrimInt
    + CheckedAdd
    + CheckedSub
    + CheckedMul
    + CheckedDiv
    + CheckedRem
    + CheckedShl
    + CheckedShr
    + CheckedNeg
    + TryFrom<i64>
    + TryFrom<u64>
    + Display
{
    fn wrap(self) -> ConstValue;
    fn unwrap(v: ConstValue) -> Option<Self>;
}

impl Scalar for i8 {
    fn wrap(self) -> ConstValue {
        ConstValue::Int8(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::Int8(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for i16 {
    fn wrap(self) -> ConstValue {
        ConstValue::Int16(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::Int16(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for i32 {
    fn wrap(self) -> ConstValue {
        ConstValue::Int32(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::Int32(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for i64 {
    fn wrap(self) -> ConstValue {
        ConstValue::Int64(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::Int64(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for u8 {
    fn wrap(self) -> ConstValue {
        ConstValue::UInt8(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::UInt8(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for u16 {
    fn wrap(self) -> ConstValue {
        ConstValue::UInt16(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::UInt16(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for u32 {
    fn wrap(self) -> ConstValue {
        ConstValue::UInt32(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::UInt32(x) => Some(x),
            _ => None,
        }
    }
}

impl Scalar for u64 {
    fn wrap(self) -> ConstValue {
        ConstValue::UInt64(self)
    }
    fn unwrap(v: ConstValue) -> Option<Self> {
        match v {
            ConstValue::UInt64(x) => Some(x),
            _ => None,
        }
    }
}

impl<T: Scalar> Width for In<T> {
    fn signed(&self, v: i64) -> Option<ConstValue> {
        T::try_from(v).ok().map(Scalar::wrap)
    }

    fn unsigned(&self, v: u64) -> Option<ConstValue> {
        T::try_from(v).ok().map(Scalar::wrap)
    }

    fn holds(&self, v: ConstValue) -> bool {
        T::unwrap(v).is_some()
    }

    fn bounds(&self) -> (String, String) {
        (T::min_value().to_string(), T::max_value().to_string())
    }

    fn binary(&self, op: BinaryOp, a: ConstValue, b: ConstValue) -> Option<ConstValue> {
        use BinaryOp as B;
        let a = T::unwrap(a)?;
        let b = T::unwrap(b)?;
        let v = match op {
            B::Add => a.checked_add(&b)?,
            B::Sub => a.checked_sub(&b)?,
            B::Mul => a.checked_mul(&b)?,
            B::Div => a.checked_div(&b)?,
            B::Mod => a.checked_rem(&b)?,
            B::BitAnd => a & b,
            B::BitOr => a | b,
            B::BitXor => a ^ b,
            B::Shl => a.checked_shl(b.to_u32()?)?,
            B::Shr => a.checked_shr(b.to_u32()?)?,
            B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge | B::And | B::Or => return None,
        };
        Some(v.wrap())
    }

    fn compare(&self, op: BinaryOp, a: ConstValue, b: ConstValue) -> Option<bool> {
        use BinaryOp as B;
        let a = T::unwrap(a)?;
        let b = T::unwrap(b)?;
        Some(match op {
            B::Eq => a == b,
            B::Ne => a != b,
            B::Lt => a < b,
            B::Le => a <= b,
            B::Gt => a > b,
            B::Ge => a >= b,
            _ => return None,
        })
    }

    fn neg(&self, a: ConstValue) -> Option<ConstValue> {
        T::unwrap(a)?.checked_neg().map(Scalar::wrap)
    }

    fn not(&self, a: ConstValue) -> Option<ConstValue> {
        Some((!T::unwrap(a)?).wrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_enters_a_width_or_does_not() {
        let w = width(PrimitiveType::UInt8).unwrap();
        assert_eq!(w.signed(255), Some(ConstValue::UInt8(255)));
        assert_eq!(w.signed(256), None);
        assert_eq!(w.signed(-1), None);
        assert_eq!(w.bounds(), ("0".to_owned(), "255".to_owned()));
        let w = width(PrimitiveType::Int8).unwrap();
        assert_eq!(w.signed(-128), Some(ConstValue::Int8(-128)));
        assert_eq!(w.signed(128), None);
        let w = width(PrimitiveType::UInt).unwrap();
        assert_eq!(w.unsigned(u64::MAX), Some(ConstValue::UInt64(u64::MAX)));
        assert!(width(PrimitiveType::Bool).is_none());
    }

    #[test]
    fn an_operation_is_rusts_checked_one_in_the_width() {
        let w = width(PrimitiveType::UInt8).unwrap();
        let (a, b) = (ConstValue::UInt8(200), ConstValue::UInt8(100));
        assert_eq!(w.binary(BinaryOp::Add, a, b), None);
        assert_eq!(w.binary(BinaryOp::Sub, a, b), Some(ConstValue::UInt8(100)));
        assert_eq!(w.binary(BinaryOp::Div, a, ConstValue::UInt8(0)), None);
        assert_eq!(
            w.binary(BinaryOp::Shl, ConstValue::UInt8(1), ConstValue::UInt8(9)),
            None
        );
        assert_eq!(w.compare(BinaryOp::Lt, b, a), Some(true));
        // Another width's value is not this width's.
        assert_eq!(w.binary(BinaryOp::Add, a, ConstValue::Int64(1)), None);
        assert!(!w.holds(ConstValue::Int64(1)));
        let w = width(PrimitiveType::Int8).unwrap();
        assert_eq!(w.neg(ConstValue::Int8(-128)), None);
        assert_eq!(w.not(ConstValue::Int8(0)), Some(ConstValue::Int8(-1)));
    }
}
