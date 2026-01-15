use std::fmt;
use serde::{Deserialize, Serialize};
//use num_bigint::BigUint;
//use num_bigint::BigInt;

/// Type system for the Fiducia language
///
/// This module defines the core type representations used throughout the parser,
/// including primitive types, pointer types, and composite types.

// ============================================================================
// Data Types
// ============================================================================

/// Represents a primitive type in Fiducia
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrimitiveType {
    // Integer types
    Int,
    Int8,
    Int16,
    Int32,
    Int64,
    UInt,
    UInt8,
    UInt16,
    UInt32,
    UInt64,

    // Boolean type
    Bool,

    // Pointer types
    Void,
    Ptr,
    
}

impl PrimitiveType {
    /// Get the size in bytes for this primitive type
    pub fn size_bytes(&self) -> Option<usize> {
        match self {
            PrimitiveType::Int8 | PrimitiveType::UInt8 => Some(1),
            PrimitiveType::Int16 | PrimitiveType::UInt16 => Some(2),
            PrimitiveType::Int32 | PrimitiveType::UInt32 => Some(4),
            PrimitiveType::Int64 | PrimitiveType::UInt64 => Some(8),
            PrimitiveType::Int | PrimitiveType::UInt => None, // arbitrary size
            PrimitiveType::Bool => Some(1),
            PrimitiveType::Ptr => Some(std::mem::size_of::<usize>()),
            PrimitiveType::Void => None,
        }
    }

    /// Check if this is a signed integer type
    pub fn is_signed(&self) -> bool {
        matches!(self, PrimitiveType::Int | PrimitiveType::Int8 | PrimitiveType::Int16 | PrimitiveType::Int32 | PrimitiveType::Int64)
    }
}

impl fmt::Display for PrimitiveType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrimitiveType::Int => write!(f, "int"),
            PrimitiveType::Int8 => write!(f, "int8"),
            PrimitiveType::Int16 => write!(f, "int16"),
            PrimitiveType::Int32 => write!(f, "int32"),
            PrimitiveType::Int64 => write!(f, "int64"),
            PrimitiveType::UInt => write!(f, "uint"),
            PrimitiveType::UInt8 => write!(f, "uint8"),
            PrimitiveType::UInt16 => write!(f, "uint16"),
            PrimitiveType::UInt32 => write!(f, "uint32"),
            PrimitiveType::UInt64 => write!(f, "uint64"),
            PrimitiveType::Void => write!(f, "void"),
            PrimitiveType::Bool => write!(f, "bool"),
            PrimitiveType::Ptr => write!(f, "ptr"),
        }
    }
}

/// Represents a complete type in Fiducia (primitive or pointer)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Primitive(PrimitiveType),
    Pointer(Box<Type>),
    Struct(String),
}

impl Type {
    /// Check if this type is a pointer
    pub fn is_pointer(&self) -> bool {
        matches!(self, Type::Pointer(_))
    }

    /// Dereference a pointer type
    pub fn deref(&self) -> Option<&Type> {
        match self {
            Type::Pointer(inner) => Some(inner),
            _ => None,
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Primitive(prim) => write!(f, "{}", prim),
            Type::Pointer(inner) => write!(f, "ptr<{}>", inner),
            Type::Struct(name) => write!(f, "{}", name),
        }
    }
}

