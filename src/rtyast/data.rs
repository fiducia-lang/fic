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

use crate::typ::rtyp::Typ;

use super::expr::Expr;

/// A constant declaration: `const NAME: Type = expr;`.
///
/// `NAME` uses `SCREAMING_SNAKE_CASE` by convention. The value is folded
/// at compile time; it may reference previously declared constants and
/// `sizeof` of declared types.
#[derive(Debug, Clone)]
pub struct ConstDecl {
    /// Constant name.
    pub name: String,
    /// Declared type.
    pub ty: Typ,
    /// Right-hand side expression (const-folding subset).
    pub value: Expr,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}
