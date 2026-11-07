//! `rast`, the resolved AST: the program as written, with every name an
//! id.
//!
//! Every reference names the node it denotes: a channel its endpoint PDs,
//! a mapping its region, a call its foreign function, a variable its
//! declaration. Duplicates are rejected, and the vaddrs allocated once
//! every program is resolved. Types stay as written (`TypeRef`), and
//! constants unevaluated.
//!
//! `rast` defines a node only where resolution changes its content and
//! typing changes it again (one typing leaves as resolved is `base`'s); a
//! declaration that names nothing (a memory region, a protection domain) is
//! the AST's own node, cloned into its arena. `rast` owns all its data, so
//! the AST can be dropped once it is built.

pub mod body;
mod data;
mod desugar;
pub mod env;
pub mod expr;
mod mkids;
pub mod program;
pub mod scope;
pub mod system;
mod vaddr;
mod validation;

pub use body::{Bodies, Body, BodyVar, Comm, Event, EventBody, Proc, ProcBody, Stmt};
pub use env::{
    build, build_data, build_programs, build_system, lay_out, Channel, Const, Env, Field,
    ForeignFn, LocalVar, LocalVars, Rast, Struct,
};
pub use expr::{Expr, ExprKind};
