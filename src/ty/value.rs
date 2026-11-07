//! A constant's value: a Rust integer of its fic width, or a bool.

use std::fmt;

use derive_more::{From, TryInto};
use serde::Serialize;

use crate::ast::PrimitiveType;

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

    /// The value as an `i128`, which holds every width; `None` for a bool.
    #[must_use]
    pub fn integer(self) -> Option<i128> {
        match self {
            ConstValue::Int8(v) => Some(v.into()),
            ConstValue::Int16(v) => Some(v.into()),
            ConstValue::Int32(v) => Some(v.into()),
            ConstValue::Int64(v) => Some(v.into()),
            ConstValue::UInt8(v) => Some(v.into()),
            ConstValue::UInt16(v) => Some(v.into()),
            ConstValue::UInt32(v) => Some(v.into()),
            ConstValue::UInt64(v) => Some(v.into()),
            ConstValue::Bool(_) => None,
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
