//! A type as written, its names resolved: what a declaration's annotation
//! denotes before typing. `tast` lowers it to its `Ty`.

use serde::Serialize;

use crate::ast::PrimitiveType;

use super::id::{ConstId, LocalStructId, StructId};

/// A type as written, its names resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum TypeRef {
    /// `int32`, `bool`, `Address`, ...
    Prim(PrimitiveType),
    /// A struct.
    Struct(StructRef),
    /// `T[N]`.
    Array {
        /// Element type.
        elem: Box<TypeRef>,
        /// Element count.
        len: ArrayLen,
    },
}

/// A struct a type names: the system's, or the enclosing program's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StructRef {
    /// In the system's arena.
    System(StructId),
    /// In the enclosing program's arena.
    Local(LocalStructId),
}

/// An array's element count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArrayLen {
    /// A literal count.
    Lit(u64),
    /// A system const.
    Const(ConstId),
}
