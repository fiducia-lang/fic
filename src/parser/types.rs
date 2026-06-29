//! Core data types for the Fiducia language.
//!
//! Defines addresses, page sizes, memory permissions, and the Fiducia type system
//! (primitive types, pointers, structs).
//!
//! ## Page Sizes
//!
//! Memory region sizes and virtual addresses must be aligned to one of two page granularities
//! (seL4 AArch64):
//!
//! | Literal     | Size  | Name  |
//! |-------------|-------|-------|
//! | `0x1000`    | 4 KiB | Small |
//! | `0x200000`  | 2 MiB | Large |
//!
//! The page size defaults to `0x1000` (4 KiB) if omitted.
//!
//! ## Memory Permissions
//!
//! Mappings take a permission string literal (case-insensitive, order-insensitive):
//!
//! | String   | Access          |
//! |----------|-----------------|
//! | `"r"`    | Read-only       |
//! | `"rw"`   | Read-write      |
//! | `"rx"`   | Read-execute    |
//! | `"rwx"`  | Read-write-execute |
//! | `"x"`    | Execute-only    |
//! | `"wx"`   | Write-execute   |
//!
//! Write-only (`"w"`) is rejected. Character order does not matter: `"wr"` equals `"rw"`.
//!
//! ## Variable Types
//!
//! Types are used in top-level variable declarations and process bodies.
//!
//! **Primitive types:**
//!
//! | Type     | Width  | Signed |
//! |----------|--------|--------|
//! | `int`    | arbitrary | yes |
//! | `int8`   | 8-bit  | yes    |
//! | `int16`  | 16-bit | yes    |
//! | `int32`  | 32-bit | yes    |
//! | `int64`  | 64-bit | yes    |
//! | `uint`   | arbitrary | no  |
//! | `uint8`  | 8-bit  | no     |
//! | `uint16` | 16-bit | no     |
//! | `uint32` | 32-bit | no     |
//! | `uint64` | 64-bit | no     |
//! | `bool`   | 1-byte | —         |
//! | `byte`   | 1-byte | no        |
//! | `Address`| platform-width | — |
//!
//! **Struct type:** any identifier not matching a primitive — e.g. `MyStruct`
//!
//! Pointer types (`ptr<T>`) are intentionally absent — all memory access goes
//! through named, declared `Mapping`s.

use serde::{Deserialize, Serialize, Serializer};
use std::fmt::{self, Display, Formatter};
use winnow::ascii::dec_uint;
use winnow::combinator::{alt, delimited, opt};
use winnow::error::StrContext;
use winnow::Parser;

use super::lexer::{identifier, keyword, reserved, ws, PResult};

// ============================================================================
// Address Type
// ============================================================================

/// A 64-bit memory address, parsed from hex literals (e.g., `0x1000`).
///
/// Used for memory region sizes, physical addresses, and virtual addresses.
///
/// Always 64-bit to match seL4 Microkit targets. When the common data layer
/// is implemented, add `From<Address> for usize` (Rust FFI) and expose as
/// `uintptr_t` (C FFI).
///
/// ```
/// use fic::parser::Address;
///
/// let addr = Address::new(0x1000);
/// assert_eq!(addr.value(), 0x1000);
/// assert_eq!(format!("{addr}"), "0x1000");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Address(u64);

impl Address {
    /// Create a new address from a raw `u64` value.
    pub fn new(value: u64) -> Self {
        Address(value)
    }

    /// Return the raw `u64` value.
    pub fn value(&self) -> u64 {
        self.0
    }

    /// Check if the address is aligned to the given page size.
    ///
    /// ```
    /// use fic::parser::types::{Address, PageSize};
    ///
    /// let aligned = Address::new(0x1000);
    /// assert!(aligned.is_aligned(PageSize::Small));
    ///
    /// let unaligned = Address::new(0x1001);
    /// assert!(!unaligned.is_aligned(PageSize::Small));
    /// ```
    pub fn is_aligned(&self, page_size: PageSize) -> bool {
        self.0.is_multiple_of(page_size.value())
    }

    /// Format as hex with underscore grouping every 3 digits: `0x3_000_000`.
    pub fn to_hex_grouped(&self) -> String {
        let hex = format!("{:x}", self.0);
        let chars: Vec<char> = hex.chars().collect();
        let mut result = String::new();
        for (i, ch) in chars.iter().enumerate() {
            if i > 0 && (chars.len() - i).is_multiple_of(3) {
                result.push('_');
            }
            result.push(*ch);
        }
        format!("0x{result}")
    }
}

impl Serialize for Address {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex_grouped())
    }
}

// ============================================================================
// Page Size
// ============================================================================

/// Page sizes supported by seL4 on `AArch64`.
///
/// - `Small` = 4 KiB (`0x1000`)
/// - `Large` = 2 MiB (`0x200000`)
///
/// ```
/// use fic::parser::PageSize;
///
/// assert_eq!(PageSize::Small.value(), 0x1000);
/// assert_eq!(PageSize::default(), PageSize::Small);
/// ```
#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PageSize {
    /// 4 KiB page.
    #[default]
    Small = 0x1000,
    /// 2 MiB large page.
    Large = 0x0020_0000,
}

impl PageSize {
    /// Return the page size in bytes.
    pub fn value(&self) -> u64 {
        *self as u64
    }
}

/// The address does not correspond to a valid [`PageSize`].
#[derive(Debug, PartialEq)]
pub struct InvalidPageSize;

impl TryFrom<Address> for PageSize {
    type Error = InvalidPageSize;

    fn try_from(value: Address) -> Result<Self, Self::Error> {
        match value.0 {
            0x1000 => Ok(PageSize::Small),
            0x0020_0000 => Ok(PageSize::Large),
            _ => Err(InvalidPageSize),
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

impl PartialEq<PageSize> for Address {
    fn eq(&self, other: &PageSize) -> bool {
        self.0 == other.value()
    }
}

impl Display for PageSize {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            PageSize::Small => write!(f, "4KiB"),
            PageSize::Large => write!(f, "2MiB"),
        }
    }
}

// ============================================================================
// Permission
// ============================================================================

/// Memory access permissions for mappings.
///
/// Parsed from string literals like `"rw"`, `"rx"`, `"rwx"`.
///
/// ```
/// use fic::parser::Permission;
///
/// let perm = Permission::from_str("rw").unwrap();
/// assert_eq!(perm, Permission::RW);
/// assert_eq!(perm.as_str(), "rw");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    /// Read-only.
    R,
    /// Read-write.
    RW,
    /// Read-execute.
    RX,
    /// Read-write-execute.
    RWX,
    /// Execute-only.
    X,
    /// Write-execute.
    WX,
}

impl Permission {
    /// Parse a permission string (case-insensitive, order-insensitive).
    ///
    /// Characters are sorted before matching, so `"wr"` is equivalent to `"rw"`.
    /// Write-only (`"w"`) is rejected — a read or execute permission is required.
    pub fn from_str(s: &str) -> Result<Self, String> {
        let mut chars: Vec<char> = s.to_lowercase().chars().collect();
        chars.sort_unstable();
        let sorted: String = chars.into_iter().collect();
        match sorted.as_str() {
            "r" => Ok(Permission::R),
            "rw" => Ok(Permission::RW),
            "rx" => Ok(Permission::RX),
            "rwx" => Ok(Permission::RWX),
            "x" => Ok(Permission::X),
            "wx" => Ok(Permission::WX),
            _ => Err(format!(
                "Invalid permission '{s}'. Must be a combination of r, w, x (not write-only)"
            )),
        }
    }

    /// Return the canonical lowercase string representation.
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

    /// Return the Microkit integer representation.
    pub fn as_int(&self) -> u8 {
        match self {
            Permission::R => 0b1,
            Permission::RW => 0b11,
            Permission::X => 0b100,
            Permission::RX => 0b101,
            Permission::WX => 0b110,
            Permission::RWX => 0b111,
        }
    }
}

impl Display for Address {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

impl fmt::LowerHex for Address {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, f)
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
// Variable Types
// ============================================================================

/// A primitive type in Fiducia.
///
/// Covers signed/unsigned integers of various widths, booleans, `byte`, and `Address`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum PrimitiveType {
    /// Arbitrary-precision signed integer.
    Int,
    /// 8-bit signed integer.
    Int8,
    /// 16-bit signed integer.
    Int16,
    /// 32-bit signed integer.
    Int32,
    /// 64-bit signed integer.
    Int64,
    /// Arbitrary-precision unsigned integer.
    UInt,
    /// 8-bit unsigned integer.
    UInt8,
    /// 16-bit unsigned integer.
    UInt16,
    /// 32-bit unsigned integer.
    UInt32,
    /// 64-bit unsigned integer.
    UInt64,
    /// Boolean type.
    Bool,
    /// 8-bit unsigned byte (register values, single-byte flags).
    Byte,
    /// Platform-width virtual/physical address; arithmetic is defined on it.
    Address,
}

impl PrimitiveType {
    /// Inclusive value range for integer-family types, in the const-fold
    /// domain (`i64`). `None` for `Bool` (not integer-valued).
    ///
    /// Used to validate folded constants — including negated ones — against
    /// the declared type: literals are unsigned (`dec_uint`), negation is
    /// the unary operator, and the *declared type* is what bounds the final
    /// value (e.g. `const X: int8 = -128;` is in range, `-129` is not).
    /// Arbitrary-precision `int` spans the full fold domain; unsigned types
    /// wider than the fold domain (`uint64`, `uint`, `Address`) are bounded
    /// above by `i64::MAX` until the folder grows a wider domain.
    pub fn value_range(self) -> Option<(i64, i64)> {
        match self {
            Self::Int | Self::Int64 => Some((i64::MIN, i64::MAX)),
            Self::Int8 => Some((i64::from(i8::MIN), i64::from(i8::MAX))),
            Self::Int16 => Some((i64::from(i16::MIN), i64::from(i16::MAX))),
            Self::Int32 => Some((i64::from(i32::MIN), i64::from(i32::MAX))),
            Self::UInt | Self::UInt64 | Self::Address => Some((0, i64::MAX)),
            Self::UInt8 | Self::Byte => Some((0, i64::from(u8::MAX))),
            Self::UInt16 => Some((0, i64::from(u16::MAX))),
            Self::UInt32 => Some((0, i64::from(u32::MAX))),
            Self::Bool => None,
        }
    }

    /// Get the size in bytes, or `None` for arbitrary-precision / platform-width types.
    pub fn size_bytes(&self) -> Option<usize> {
        match self {
            PrimitiveType::Int8
            | PrimitiveType::UInt8
            | PrimitiveType::Bool
            | PrimitiveType::Byte => Some(1),
            PrimitiveType::Int16 | PrimitiveType::UInt16 => Some(2),
            PrimitiveType::Int32 | PrimitiveType::UInt32 => Some(4),
            PrimitiveType::Int64 | PrimitiveType::UInt64 => Some(8),
            PrimitiveType::Int | PrimitiveType::UInt | PrimitiveType::Address => None,
        }
    }

    /// Returns `true` if this is a signed integer type.
    pub fn is_signed(&self) -> bool {
        matches!(
            self,
            PrimitiveType::Int
                | PrimitiveType::Int8
                | PrimitiveType::Int16
                | PrimitiveType::Int32
                | PrimitiveType::Int64
        )
    }
}

impl Display for PrimitiveType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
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
            PrimitiveType::Bool => write!(f, "bool"),
            PrimitiveType::Byte => write!(f, "byte"),
            PrimitiveType::Address => write!(f, "Address"),
        }
    }
}

/// The length of a fixed-size array type: an integer literal or a reference to
/// a declared integer `const`. Resolved to a concrete count during data-layer
/// validation (`pass/data.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum ArraySize {
    /// An integer literal, e.g. `byte[1024]`.
    Lit(u64),
    /// A reference to a declared `const`, e.g. `byte[PACKET_BUFFER_SIZE]`.
    Named(String),
}

impl Display for ArraySize {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            ArraySize::Lit(n) => write!(f, "{n}"),
            ArraySize::Named(name) => write!(f, "{name}"),
        }
    }
}

/// A complete type in Fiducia — primitive, named struct, or fixed-size array.
///
/// Pointer types (`ptr<T>`) are intentionally excluded from the Fiducia type
/// system. All memory access goes through named, declared mappings.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub enum Type {
    /// A primitive type like `int32`, `bool`, `byte`, or `Address`.
    Primitive(PrimitiveType),
    /// A named struct type.
    Struct(String),
    /// A fixed-size array `T[N]` — `N` contiguous elements of `T`. `N` is a
    /// compile-time constant (literal or declared `const`), so `sizeof` stays
    /// statically computable (`sizeof(T[N]) = N * sizeof(T)`).
    Array {
        /// Element type.
        elem: Box<Type>,
        /// Element count.
        size: ArraySize,
    },
}

impl Display for Type {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Type::Primitive(prim) => write!(f, "{prim}"),
            Type::Struct(name) => write!(f, "{name}"),
            Type::Array { elem, size } => write!(f, "{elem}[{size}]"),
        }
    }
}

/// Parse a single typed identifier in `ident: Type` form.
///
/// Returns `(Type, name)` — the canonical storage order used throughout
/// the AST — so callers get a `(Type, String)` pair without any
/// field-order gymnastics.
///
/// ```text
/// x: int        →  (Type::Primitive(Int), "x")
/// pkt: uint32   →  (Type::Primitive(UInt32), "pkt")
/// ```
pub fn typed_param<'i>(input: &mut &'i str) -> PResult<(Type, String)> {
    let (name, _, ty) = (identifier, (ws, ':', ws), parse).parse_next(input)?;
    Ok((ty, name.to_string()))
}

/// Parse a type expression, including an optional fixed-size array suffix.
///
/// ```text
/// Type     ::= BaseType ('[' ArrayLen ']')?
/// BaseType ::= int | int8 | int16 | int32 | int64
///            | uint | uint8 | uint16 | uint32 | uint64
///            | bool | byte | Address | StructName
/// ArrayLen ::= integer-literal | const-name
/// ```
pub fn parse<'i>(input: &mut &'i str) -> PResult<Type> {
    (
        base_type,
        opt(delimited((ws, '[', ws), array_size, (ws, ']'))),
    )
        .map(|(base, size)| match size {
            Some(size) => Type::Array {
                elem: Box::new(base),
                size,
            },
            None => base,
        })
        .parse_next(input)
}

/// Parse a fixed-size array length: an integer literal or a `const` name.
fn array_size<'i>(input: &mut &'i str) -> PResult<ArraySize> {
    alt((
        dec_uint.map(ArraySize::Lit),
        identifier.map(|name: &str| ArraySize::Named(name.to_string())),
    ))
    .context(StrContext::Label(
        "array length (integer literal or const name)",
    ))
    .parse_next(input)
}

/// Parse a base (non-array) type expression.
fn base_type<'i>(input: &mut &'i str) -> PResult<Type> {
    alt((
        alt((
            reserved(keyword::INT).value(Type::Primitive(PrimitiveType::Int)),
            reserved(keyword::INT8).value(Type::Primitive(PrimitiveType::Int8)),
            reserved(keyword::INT16).value(Type::Primitive(PrimitiveType::Int16)),
            reserved(keyword::INT32).value(Type::Primitive(PrimitiveType::Int32)),
            reserved(keyword::INT64).value(Type::Primitive(PrimitiveType::Int64)),
        ))
        .context(StrContext::Label("int type")),
        alt((
            reserved(keyword::UINT).value(Type::Primitive(PrimitiveType::UInt)),
            reserved(keyword::UINT8).value(Type::Primitive(PrimitiveType::UInt8)),
            reserved(keyword::UINT16).value(Type::Primitive(PrimitiveType::UInt16)),
            reserved(keyword::UINT32).value(Type::Primitive(PrimitiveType::UInt32)),
            reserved(keyword::UINT64).value(Type::Primitive(PrimitiveType::UInt64)),
        ))
        .context(StrContext::Label("uint type")),
        reserved(keyword::BOOL)
            .value(Type::Primitive(PrimitiveType::Bool))
            .context(StrContext::Label("bool type")),
        reserved(keyword::BYTE)
            .value(Type::Primitive(PrimitiveType::Byte))
            .context(StrContext::Label("byte type")),
        reserved(keyword::ADDRESS)
            .value(Type::Primitive(PrimitiveType::Address))
            .context(StrContext::Label("Address type")),
        // Fallback: any other identifier is a named struct type, resolved
        // against the `.fis` struct declarations during validation (#124).
        identifier
            .map(|name: &str| Type::Struct(name.to_string()))
            .context(StrContext::Label("struct type name")),
    ))
    .parse_next(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty(src: &str) -> Type {
        let mut input = src;
        parse(&mut input).expect("parse type")
    }

    #[test]
    fn parses_scalar_types() {
        assert_eq!(ty("uint32"), Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(ty("byte"), Type::Primitive(PrimitiveType::Byte));
        assert_eq!(ty("Packet"), Type::Struct("Packet".to_string()));
    }

    #[test]
    fn parses_fixed_size_array() {
        assert_eq!(
            ty("byte[16]"),
            Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Lit(16),
            }
        );
        assert_eq!(
            ty("byte[PACKET_BUFFER_SIZE]"),
            Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Named("PACKET_BUFFER_SIZE".to_string()),
            }
        );
    }
}
