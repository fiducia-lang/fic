//! What a name in a body resolves to, by id: a variable and what declared
//! it, and the foreign function a call reaches.

use serde::Serialize;

use super::id::{BodyVarId, ChanId, ConstId, ImportId, LocalVarId, ModuleId};

/// What a variable name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarRef {
    /// A body variable of the enclosing process or event.
    Body(BodyVarId),
    /// A local variable of the enclosing program.
    Local(LocalVarId),
    /// A system const.
    Const(ConstId),
}

/// What declared a body variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BodyVarKind {
    /// A process parameter, in scope for the whole body; read-only.
    Param,
    /// A process `x: T;`, in scope from there to the end of its sequence.
    Decl,
    /// A receive binder `c?x`, in scope for the prefix's continuation.
    Binder {
        /// The channel received on.
        chan: ChanId,
    },
    /// An event carrier, in scope for the whole event; read-only.
    Carrier,
    /// An event `x: T;`, in scope from there to the end of the event.
    EventDecl,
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
