//! `rast`, the resolved AST: the program as written, with every name an
//! id.
//!
//! Every reference names the node it denotes: a channel its endpoint PDs,
//! a mapping its region, a call its foreign function, a variable its
//! declaration. Duplicates are rejected and vaddrs allocated before a
//! `Env` exists. Types stay as written (`TypeRef`), and constants
//! unevaluated.
//!
//! `rast` defines a node only where resolution changes its content; a
//! declaration that names nothing (a memory region, a protection domain) is
//! the AST's own node, cloned into its arena. `rast` owns all its data, so
//! the AST can be dropped once it is built.

pub mod body;
mod check;
pub mod expr;
pub mod id;
mod ids;
mod layout;
pub mod program;
pub mod scope;
pub mod system;
pub mod tree;

pub use body::{
    Bodies, BodyVar, BodyVarKind, Comm, Event, EventBody, Proc, ProcBody, ProgramBodies, Stmt,
};
pub use expr::{Callee, Expr, ExprKind, ForeignFnRef, VarRef};
pub use id::{
    BodyVarId, ChanId, ConstId, EventId, IdVec, Idx, ImportId, LocalStructId, LocalVarId,
    MappingId, ModuleId, MrId, PdId, ProcId, StructId,
};
pub use program::{Entry, EventDecl, Import, LocalVar, ProcessDecl, Program};
pub use system::{
    Buffer, Channel, ChannelEnd, Composition, Const, Endpoint, Field, Mapping, Struct,
};
pub use tree::{build, ArrayLen, Env, Rast, StructRef, TypeRef};
