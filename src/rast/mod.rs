//! `rast`, the resolved AST: the program as written, with every name an
//! id. Between the AST and `tast` (the typed AST) in the chain
//! `ast → rast → tast → ccfg`.
//!
//! Every reference names the node it denotes: a channel its endpoint PDs,
//! a mapping its region, a call its foreign function, a variable its
//! declaration. Duplicates are rejected and vaddrs allocated before a
//! `Rast` exists. Types stay as written (`TypeRef`), and constants
//! unevaluated; both are `tast`'s.

pub mod body;
pub mod expr;
pub mod id;
pub mod program;
pub mod scope;
pub mod system;
pub mod tree;

pub use body::{Comm, Local, LocalKind, Proc, Stmt};
pub use expr::{Call, Callee, Expr, ExprKind, ForeignFnRef, VarRef};
pub use id::{
    ChanId, ConstId, EventId, GlobalId, IdVec, Idx, ImportId, LocalId, LocalStructId, MappingId,
    ModuleId, MrId, PdId, ProcId, ProgId, StructId,
};
pub use program::{Entry, EventDecl, Global, Import, Mapping, ProcessDecl, Program};
pub use system::{
    Buffer, Channel, ChannelEnd, Composition, Const, Field, MemoryRegion, Pd, Struct,
};
pub use tree::{build, ArrayLen, Rast, Resolved, StructRef, TypeRef};
