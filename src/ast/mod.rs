//! The AST: the nodes the parsers produce for a `.fis` (the system
//! description) and a `.fi` (a protection domain's program), one file per
//! node family, flat-re-exported here, and [`RawAst`], the project: the
//! one node over both, so neither file imports the other. `parser/`
//! depends on this module, never the reverse.

use serde::Serialize;

pub mod channel;
pub mod conveyor;
pub mod data;
pub mod event;
pub mod expr;
pub mod infoflow;
pub mod process;
pub mod program;
pub mod statement;
pub mod system;
pub mod types;

pub use channel::{ChannelBuffer, ChannelDecl, ChannelKind};
pub use conveyor::{BeltDecl, ConveyorDecl, Member};
pub use data::{ConstDecl, DataDecl, StructDecl, StructField};
pub use event::{CommKind, Event, EvtDecl, IrqKind};
pub use expr::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
pub use infoflow::SecurityLabel;
pub use process::{BindAnnotation, Process, ProcessDecl};
pub use program::{EntryBinding, Import, MappingDecl, Program};
pub use statement::{Assign, Dbg, DbgArg, Statement, VarDecl};
pub use system::{MemoryRegionDecl, ProtectionDomainDecl, System, SystemDecl};
pub use types::{
    Address, ArraySize, InvalidPageSize, InvalidPermission, PageSize, Permission, PrimitiveType,
    Type,
};

/// A parsed project: the `.fis` system description and its programs, one
/// per protection domain.
///
/// Produced by [`crate::frontend::parse_sources`], which binds each PD to
/// its `.fi` (`eth_outer.fi` implements the PD `eth_outer`).
#[derive(Debug, Clone, Serialize)]
pub struct RawAst {
    /// The system description AST.
    pub system: System,
    /// Each protection domain's program, `programs[i]` implementing
    /// `system.protection_domains[i]`.
    pub programs: Vec<Program>,
}
