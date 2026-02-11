use std::fmt;
use serde::{Deserialize, Serialize};

/// Type system for the Fiducia language
///
/// This module defines the core type representations used throughout the parser,
/// including primitive types, pointer types, and address types.

// ============================================================================
// Address Type
// ============================================================================

/// Address type for pointers and memory addresses
/// Parsed from hex literals (e.g., 0x1000)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Address(u64);

impl Address {
    pub fn new(value: u64) -> Self {
        Address(value)
    }

    pub fn value(&self) -> u64 {
        self.0
    }

    /// Check if the address is aligned to the given page size
    pub fn is_aligned(&self, page_size: PageSize) -> bool {
        self.0 % page_size.value() == 0
    }
}

// ============================================================================
// Page Size
// ============================================================================

/// Page sizes supported by seL4
#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageSize {
    Small = 0x1000,   // 4KiB
    Large = 0x200000, // 2MiB
}

impl PageSize {
    pub fn value(&self) -> u64 {
        *self as u64
    }
}

impl Default for PageSize {
    fn default() -> Self {
        PageSize::Small
    }
}

impl TryFrom<Address> for PageSize {
    type Error = String;

    fn try_from(value: Address) -> Result<Self, Self::Error> {
        match value.0 {
            0x1000 => Ok(PageSize::Small),
            0x200000 => Ok(PageSize::Large),
            _ => Err(format!("0x{:X} is not a valid PageSize", value.0)),
        }
    }
}

// Allows: page == 0x1000
impl PartialEq<u64> for PageSize {
    fn eq(&self, other: &u64) -> bool {
        self.value() == *other
    }
}

// Allows: 0x1000 == page
impl PartialEq<PageSize> for u64 {
    fn eq(&self, other: &PageSize) -> bool {
        *self == other.value()
    }
}

impl PartialEq<Address> for PageSize {
    fn eq(&self, other: &Address) -> bool {
        self.value() == other.0
    }
}

// Optional: Implement the reverse so Address == PageSize also works
impl PartialEq<PageSize> for Address {
    fn eq(&self, other: &PageSize) -> bool {
        self.0 == other.value()
    }
}

impl fmt::Display for PageSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PageSize::Small => write!(f, "4KiB"),
            PageSize::Large => write!(f, "2MiB"),
        }
    }
}

// ============================================================================
// Permission
// ============================================================================

/// Memory access permissions
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    R,
    RW,
    RX,
    RWX,
    X,
    WX,
}

impl Permission {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "r" => Ok(Permission::R),
            "rw" => Ok(Permission::RW),
            "rx" => Ok(Permission::RX),
            "rwx" => Ok(Permission::RWX),
            "x" => Ok(Permission::X),
            "wx" => Ok(Permission::WX),
            _ => Err(format!("Invalid permission: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::R => "r",
            Permission::RW => "rw",
            Permission::RX => "rx",
            Permission::RWX => "rwx",
            Permission::X => "x",
            Permission::WX => "wx",
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

impl From<u64> for Address {
    fn from(value: u64) -> Self {
        Address(value)
    }
}

impl From<Address> for u64 {
    fn from(addr: Address) -> Self {
        addr.0
    }
}

// ============================================================================
// Data Types
// ============================================================================

/// Represents a primitive type in Fiducia
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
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
    //Ptr,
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
            //PrimitiveType::Ptr => Some(std::mem::size_of::<usize>()),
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
        }
    }
}

/// Represents a complete type in Fiducia (primitive or pointer)
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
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