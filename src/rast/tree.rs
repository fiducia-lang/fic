//! The root of the resolved AST, and the types every family shares.
//!
//! [`Rast`] holds the system's arenas, one [`Program`] per `.fi`, and the
//! imported files' paths. It owns its data: names, spans and file names
//! are copied, so it outlives the AST it was built from.

use std::path::PathBuf;

use serde::Serialize;

use crate::ast::PrimitiveType;

use super::id::{ChanId, ConstId, IdVec, LocalStructId, ModuleId, MrId, PdId, ProgId, StructId};
use super::{Channel, Composition, Const, MemoryRegion, Pd, Program, Struct};

/// A resolved project: every name a reference to the node it denotes.
#[derive(Debug, Clone, Serialize)]
pub struct Rast {
    /// The `.fis` file, for diagnostics.
    pub file: String,
    /// Memory regions, in source order.
    pub mrs: IdVec<MrId, MemoryRegion>,
    /// Protection domains, in source order.
    pub pds: IdVec<PdId, Pd>,
    /// Channels, in source order.
    pub chans: IdVec<ChanId, Channel>,
    /// System structs, in source order.
    pub structs: IdVec<StructId, Struct>,
    /// System consts, in source order.
    pub consts: IdVec<ConstId, Const>,
    /// The `System =` composition, if written.
    pub composition: Option<Composition>,
    /// One program per `.fi`, in file-discovery order.
    pub programs: IdVec<ProgId, Program>,
    /// Every imported file, by its normalised path: the key into
    /// [`ForeignModules`](crate::foreign::ForeignModules), which stays the
    /// store of the files' contents beside the tree (as rustc's crate store
    /// beside HIR).
    pub modules: IdVec<ModuleId, PathBuf>,
}

/// A type as written, its names resolved. Lowering it to a semantic type
/// is `tast`'s.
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
    /// In [`Rast::structs`].
    System(StructId),
    /// In the enclosing [`Program::structs`].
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
