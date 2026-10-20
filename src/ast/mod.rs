//! Abstract Syntax Tree type definitions for the Fiducia language.
//!
//! This module defines the AST nodes produced by the parsers for both
//! `.fis` (system description) and `.fi` (program implementation) files.

use serde::Serialize;

pub mod channel;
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
pub use data::{ConstDecl, DataDecl, StructDecl, StructField};
pub use event::{CommKind, Event, EvtDecl, IrqKind};
pub use expr::{BinaryOp, CExpr, Expr, ExprKind, Lit, UnaryOp};
pub use infoflow::SecurityLabel;
pub use process::{BindAnnotation, Process, ProcessDecl};
pub use program::{Import, MappingDecl};
pub use statement::{Assign, Statement, VarDecl};
pub use system::{MemoryRegionDecl, ProtectionDomainDecl, SystemDecl};
pub use types::{Address, ArraySize, InvalidPageSize, PageSize, Permission, PrimitiveType, Type};

// ============================================================================
// FIS AST Types (System Description)
// ============================================================================

/// A parsed `.fis` system description.
///
/// Produced by [`super::system::parse`].
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.protection_domains.len(), 1);
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct System {
    /// Struct type declarations (the data layer, #69), in source order.
    pub structs: Vec<StructDecl>,
    /// Constant declarations (the data layer, #69), in source order.
    pub consts: Vec<ConstDecl>,
    /// Shared memory region declarations, in source order.
    pub memory_regions: Vec<MemoryRegionDecl>,
    /// Protection domain declarations, in source order.
    pub protection_domains: Vec<ProtectionDomainDecl>,
    /// Channel declarations, in source order.
    pub channels: Vec<ChannelDecl>,
    /// System composition declaration, if present.
    ///
    /// `None` means the default composition: all declared PDs run in parallel.
    ///
    /// TODO: treat an absent `System =` as `System = pd1 ||| pd2 ||| ...` over all
    /// declared PDs (interleaving semantics for Microkit).
    pub system: Option<SystemDecl>,
    /// Source filename (set after parsing, used for diagnostics).
    #[serde(skip)]
    pub filename: String,
}

// ============================================================================
// Project AST Types (unified multi-file)
// ============================================================================

/// A parsed project — one `.fis` system description plus per-PD `.fi` programs.
///
/// Produced by the project compilation pipeline in `main.rs`.
#[derive(Debug, Clone, Serialize)]
pub struct Fiducia {
    /// The system description AST.
    pub system: System,
    /// Per-PD program implementations (one per `.fi` file).
    pub programs: Vec<PdProgram>,
}

/// A `.fi` program bound to its protection domain by filename convention.
///
/// The filename `eth_outer.fi` implements the PD named `eth_outer`.
#[derive(Debug, Clone, Serialize)]
pub struct PdProgram {
    /// Protection domain name (derived from `.fi` filename stem).
    pub pd_name: String,
    /// The parsed program AST.
    pub program: Program,
}

// ============================================================================
// FI AST Types (Protection Domain Implementation)
// ============================================================================

/// A parsed `.fi` program — a protection domain implementation.
///
/// Contains imports (external C/Pancake files), memory mappings, and variable declarations.
///
/// ```
/// let prog = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
/// assert_eq!(prog.imports.len(), 1);
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// External file imports.
    pub imports: Vec<Import>,
    /// Memory mapping declarations.
    pub mappings: Vec<MappingDecl>,
    /// Global variable declarations.
    pub vars: Vec<VarDecl>,
    /// Program-local struct declarations (#239) — PD-internal types (e.g.
    /// device-ring descriptors) that never cross a channel. Fields may
    /// reference system (`.fis`) structs; the C backend declares these at
    /// the top of the PD's unit.
    pub structs: Vec<StructDecl>,
    /// Computation event declarations from one or more `Events:` sections.
    pub events: Vec<EvtDecl>,
    /// Sub-process declarations from one or more `Process:` sections.
    pub processes: Vec<ProcessDecl>,
    /// Platform entry-point bindings, resolved to the owning process as each
    /// `@bind`-annotated process is parsed (a `(platform, entry)` is bound by
    /// at most one process — the parser rejects the second). Targets look
    /// entry points up here instead of re-scanning [`Self::processes`].
    pub entry_bindings: Vec<EntryBinding>,
    /// Source filename (set after parsing, used for diagnostics).
    #[serde(skip)]
    pub filename: String,
}

impl Program {
    /// An empty program, `filename`'s: what a protection domain with
    /// nothing to run implements, and what stands in for a program before
    /// its imports are read (the data layer is typed first).
    #[must_use]
    pub fn empty(filename: String) -> Self {
        Self {
            imports: Vec::new(),
            mappings: Vec::new(),
            vars: Vec::new(),
            structs: Vec::new(),
            events: Vec::new(),
            processes: Vec::new(),
            entry_bindings: Vec::new(),
            filename,
        }
    }

    /// Test support: mark every import as loaded under exactly the path it
    /// was written with — what the driver records after normalisation when
    /// the written path is already normal.
    #[cfg(test)]
    pub(crate) fn resolve_imports_as_written(&mut self) {
        for import in &mut self.imports {
            let path = import.path().to_path_buf();
            import.set_resolved(path);
        }
    }
}

/// One resolved platform entry-point binding: `@bind(<platform>.<entry>)` on
/// the process at [`Self::process`] (an index into [`Program::processes`]).
#[derive(Debug, Clone, Serialize)]
pub struct EntryBinding {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within the platform, e.g. `init` / `notified`.
    pub entry: String,
    /// Index into [`Program::processes`] of the bound process.
    pub process: usize,
}
