//! The AST: the nodes the parsers produce for a `.fis` (the system
//! description) and a `.fi` (a protection domain's program), one file per
//! node family, flat-re-exported here. `parser/` depends on this module,
//! never the reverse.

pub mod channel;
pub mod data;
pub mod event;
pub mod expr;
pub mod infoflow;
pub mod process;
pub mod program;
pub mod project;
pub mod statement;
pub mod system;
pub mod types;

pub use channel::{ChannelBuffer, ChannelDecl, ChannelKind};
pub use data::{ConstDecl, DataDecl, StructDecl, StructField};
pub use event::{CommKind, Event, EvtDecl, IrqKind};
pub use expr::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
pub use infoflow::SecurityLabel;
pub use process::{BindAnnotation, Process, ProcessDecl};
pub use program::{EntryBinding, Import, MappingDecl, Program};
pub use project::Fiducia;
pub use statement::{Assign, Statement, VarDecl};
pub use system::{MemoryRegionDecl, ProtectionDomainDecl, System, SystemDecl};
pub use types::{Address, ArraySize, InvalidPageSize, PageSize, Permission, PrimitiveType, Type};
