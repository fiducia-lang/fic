//! Abstract Syntax Tree type definitions for the Fiducia language.
//!
//! This module defines the AST nodes produced by the parsers for both
//! `.fis` (system description) and `.fi` (program implementation) files.

use serde::Serialize;

use crate::parser::process::ProcessDecl;

use super::allocator::ChannelIds;
use super::event::CompEventDecl;
use super::statement::VarDecl;

pub use super::channel::{ChannelBuffer, ChannelDecl, ChannelKind};
pub use super::data::{ConstDecl, DataDecl, StructDecl, StructField};
pub use super::program::{Import, MappingDecl};
pub use super::system::{MemoryRegionDecl, ProtectionDomainDecl, SystemDecl};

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
    /// Per-PD channel/IRQ ids, filled by the
    /// [`allocate_channel_ids`](crate::pass::allocate::allocate_channel_ids)
    /// pass once the AST is clean (empty until then).
    ///
    /// This is the single source of truth for id numbering: both
    /// [`codegen::lower`](crate::codegen::lower) (SDF/image path) and the C
    /// emitter ([`emit::c`](crate::emit::c)) read these rather than
    /// re-deriving them, so the two paths can never disagree.
    #[serde(skip)]
    pub channel_ids: ChannelIds,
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
/// Contains imports (external C/Rust files), memory mappings, and variable declarations.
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
    /// Computation event declarations from one or more `Events:` sections.
    pub events: Vec<CompEventDecl>,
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
