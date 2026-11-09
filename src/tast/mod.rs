//! `tast`, the typed AST: `rast` with every declaration and expression
//! carrying its type, as two parts: [`TyEnv`], the typed environment
//! (the declarations), and [`Bodies`], the typed bodies.
//!
//! The type sits on the node, as in `CompCert`'s Clight, never in a side
//! table. Constants, `sizeof` and array lengths are folded here, each
//! struct is laid out (packed, fields at their offsets), a receive binder
//! has its channel's payload type, and a parameter or carrier its
//! signature's. What `rast` settled stays settled: names are ids, scopes
//! are resolved, and `tast` repeats none of those checks.
//!
//! [`build`] consumes `rast`'s environment and bodies. `tast` defines a
//! node only where typing changes its content; a declaration with no type
//! is moved in as it was: a memory region and a protection domain are the
//! AST's nodes, a mapping and an entry point `base`'s.

pub mod body;
pub mod env;
pub mod expr;
mod fold;
pub mod infoflow;
mod ops;
pub mod program;
pub mod ring;
mod scope;
pub mod system;
pub mod ty;
pub mod view;

pub use body::{BodyVar, Comm, Event, Proc, Stmt};
pub use env::{
    build, build_data, build_programs, build_system, Channel, Const, Field, ForeignFn, LocalVar,
    LocalVars, Struct, Tast, TyEnv,
};
pub use expr::{Call, Expr, ExprKind};
pub use program::{Bodies, Body, EventBody, ProcBody};
pub use ring::Ring;
pub use ty::{ArrayLen, FfnSig, Ty};
pub use view::ProgramView;
