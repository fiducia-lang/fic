//! `tast`, the typed AST: `rast` with every declaration and expression
//! carrying its type.
//!
//! The type sits on the node, as in `CompCert`'s Clight, never in a side
//! table. Constants, `sizeof` and array lengths are folded here, each
//! struct is laid out (packed, fields at their offsets), a receive binder
//! has its channel's payload type, and each program knows its protection
//! domain's end of every channel. What `rast` settled stays settled: names
//! are ids, scopes are resolved, and `tast` repeats none of those checks.
//!
//! `tast` defines a node only where typing changes its content; a
//! declaration with no type (a memory region, a protection domain, an
//! entry point) is `rast`'s node, cloned. A program's mappings are its own:
//! the written ones, and each buffered channel's region at its end.

pub mod body;
pub mod check;
pub mod expr;
mod fold;
mod ops;
pub mod program;
mod scope;
pub mod system;
pub mod tree;
pub mod ty;
pub mod view;

pub use body::{Comm, Event, Local, Proc, Stmt};
pub use expr::{Call, Expr, ExprKind};
pub use program::{ChanEnd, Endpoint, EventDecl, Global, Import, Imported, ProcessDecl, Program};
pub use system::{Channel, Const, Field, Struct};
pub use tree::{build, Tast};
pub use ty::{ArrayLen, FnSig, Ty, TyNames};
pub use view::ProgramView;
