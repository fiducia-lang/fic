//! What a name in a body resolves to, by id: a variable, and the foreign
//! function a call reaches.

use serde::Serialize;

use super::id::{ConstId, GlobalId, ImportId, LocalId, ModuleId};

/// What a variable name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarRef {
    /// A variable of the enclosing process or event body.
    Local(LocalId),
    /// A global of the enclosing program.
    Global(GlobalId),
    /// A system const.
    Const(ConstId),
}

/// What a call reaches: a function fic has read. Every call resolves to
/// one, or the build fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Callee {
    /// The import the call is written through: its alias names the
    /// function in contracts and in the model.
    pub import: ImportId,
    /// The function.
    pub function: ForeignFnRef,
}

/// A foreign function: its file, and its position in that file's
/// [`ForeignModule::ffi`](crate::foreign::ForeignModule::ffi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ForeignFnRef {
    /// The imported file.
    pub module: ModuleId,
    /// Index into the file's functions.
    pub index: u32,
}
