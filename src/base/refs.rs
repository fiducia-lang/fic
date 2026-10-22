//! What a name in a body resolves to, by id: a variable, and what declared
//! it.

use serde::Serialize;

use super::id::{BodyVarId, ChanId, ConstId, LocalVarId};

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
