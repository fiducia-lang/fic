//! The AST: the nodes the parsers produce for a `.fis` (the system
//! description) and a `.fi` (a protection domain's program), one file per
//! node family, flat-re-exported here, and [`RawAst`], the project: the
//! one node over both, so neither file imports the other. `parser/`
//! depends on this module, never the reverse.

pub mod channel;
pub mod data;
pub mod event;
pub mod expr;
pub mod process;
pub mod statement;

pub use channel::{ChannelBuffer, ChannelDecl, ChannelKind};
pub use data::ConstDecl;
pub use event::{CommKind, Event, EvtDecl, IrqKind};
pub use expr::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
pub use process::{BindAnnotation, Process, ProcessDecl};
pub use statement::{Assign, Dbg, DbgArg, Statement, VarDecl};
