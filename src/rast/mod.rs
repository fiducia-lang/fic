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
mod ids;
mod layout;
pub mod program;
pub mod scope;
pub mod system;
pub mod tree;

pub use body::{Bodies, Body, BodyVar, Comm, Event, EventBody, Proc, ProcBody, Stmt};
pub use expr::{Expr, ExprKind};
pub use program::{Import, LocalVar};
pub use system::{Channel, Const, Field, Struct};
pub use tree::{build, Env, Rast};
