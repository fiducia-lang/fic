//! `.fis` data-layer AST nodes: struct types and constants (#69).
//!
//! The data layer is the system-wide vocabulary shared by every PD and by
//! the C/Pancake implementations: payload struct types (referenced by typed
//! channel buffers, #122) and layout constants. Items are flat, C-like,
//! top-level declarations in the `.fis` file:
//!
//! ```text
//! struct Packet {
//!     id: uint32;
//!     length: uint16;
//!     payload: uint8;
//! }
//!
//! const RBD_COUNT: uint = 64;
//! const RING_BYTES: uint = RBD_COUNT * sizeof(Packet);
//! ```
//!
//! Const right-hand sides parse as full [`Expr`]; `tast` folds them
//! (`tast/fold.rs`) and admits only the constant subset:
//! literals, references to other consts, `sizeof(T)`, and unary/binary
//! arithmetic — calls and runtime variables are rejected in const position.
//!
//! Language reference: [Data Layer: Structs and Constants](https://fiducia-lang.github.io/docs/lang-spec/system/data-layer.html).

use std::fmt::{self, Display, Formatter};
use std::ops::Range;

use serde::Serialize;

use super::expr::Expr;
use super::types::Type;

/// One field of a struct declaration: `name: Type;`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StructField {
    /// Field name.
    pub name: String,
    /// Field type — a primitive or another declared struct (no recursion).
    pub ty: Type,
    /// Byte span of the field in the source.
    pub span: Range<usize>,
}

/// A struct type declaration: `struct Name { field: Type; ... }`.
///
/// Struct names use `UpperCamelCase` by convention. Fields are flat — no
/// collection types, no pointers (#107); a field may be another declared
/// struct, but recursion (direct or indirect) is rejected so `sizeof` is
/// always computable at compile time. `@attr(packed)` before `struct`
/// drops the padding, as C's `__attribute__((packed))`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StructDecl {
    /// Type name.
    pub name: String,
    /// Packed: no padding, alignment 1.
    pub packed: bool,
    /// Fields, in declaration (and layout) order.
    pub fields: Vec<StructField>,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}

/// A constant declaration: `const NAME: Type = expr;`.
///
/// `NAME` uses `SCREAMING_SNAKE_CASE` by convention. The value is folded
/// at compile time; it may reference previously declared constants and
/// `sizeof` of declared types.
#[derive(Debug, Clone, Serialize)]
pub struct ConstDecl {
    /// Constant name.
    pub name: String,
    /// Declared type.
    pub ty: Type,
    /// Right-hand side expression (const-folding subset).
    pub value: Expr,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}

/// A data-layer item — dispatch type for the `.fis` top-level parser.
#[derive(Debug, Clone, Serialize)]
pub enum DataDecl {
    /// `struct Name { ... }`
    Struct(StructDecl),
    /// `const NAME: Type = expr;`
    Const(ConstDecl),
}

impl Display for StructDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|field| format!("{}: {}", field.name, field.ty))
            .collect();
        write!(f, "{}", fields.join("; "))
    }
}

impl Display for ConstDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "type: {}", self.ty)
    }
}
