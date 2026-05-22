//! Abstract Syntax Tree type definitions for the Fiducia language.
//!
//! This module defines the AST nodes produced by the parsers for both
//! `.fis` (system description) and `.fi` (program implementation) files.

use std::fmt;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::parser::process::ProcessDecl;

use super::event::CompEventDecl;
use super::infoflow::SecurityLabel;
use super::statement::VarDecl;
use super::types::{Address, PageSize, Permission, Type};

pub use super::channel::{ChannelDecl, ChannelKind};
pub use super::program::{AssignRhs, ConstructorAssign, Import, MappingDecl, VarField};
pub use super::system::{MemoryRegionDecl, ProtectionDomainDecl, SystemDecl};

// ============================================================================
// FIS AST Types (System Description)
// ============================================================================

/// A parsed `.fis` system description — a collection of top-level declarations.
///
/// Produced by [`super::system::parse`].
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.declarations.len(), 1);
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct System {
    /// The ordered list of declarations in the system file.
    pub declarations: Vec<Declaration>,
    /// Source filename (set after parsing, used for diagnostics).
    #[serde(skip)]
    pub filename: String,
}

/// A top-level declaration in a `.fis` file.
///
/// Each variant wraps a specific declaration type:
/// - `MemoryRegion` — shared memory region
/// - `ProtectionDomain` — isolated execution domain
/// - `Channel` — inter-PD communication channel
/// - `System` — system composition (which PDs run in parallel)
#[derive(Debug, Clone, Serialize)]
pub enum Declaration {
    /// A memory region declaration.
    MemoryRegion(MemoryRegionDecl),
    /// A protection domain declaration.
    ProtectionDomain(ProtectionDomainDecl),
    /// A channel declaration (sync or async).
    Channel(ChannelDecl),
    /// A system composition declaration.
    System(SystemDecl),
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
    /// Assignments in the `(): { ... }` constructor block.
    pub constructor: Vec<ConstructorAssign>,
    /// Computation event declarations from one or more `Events:` sections.
    pub events: Vec<CompEventDecl>,
    /// Sub-process declarations from one or more `Process:` sections.
    pub processes: Vec<ProcessDecl>,
    /// Source filename (set after parsing, used for diagnostics).
    #[serde(skip)]
    pub filename: String,
}
