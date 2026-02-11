//! AST type definitions for the Fiducia language
//!
//! This module defines the Abstract Syntax Tree nodes produced by the parsers.

use std::fmt;
use std::path::PathBuf;

use serde::Serialize;

use super::datatypes::{Address, PageSize, Permission, Type};
use super::infoflow::SecurityLabel;

// ============================================================================
// FIS AST Types (System Description)
// ============================================================================

/// Parsed FIS program - a collection of declarations
#[derive(Debug, Clone, Serialize)]
pub struct System {
    pub declarations: Vec<Declaration>,
}

/// A declaration in the FIS program
#[derive(Debug, Clone, Serialize)]
pub enum Declaration {
    MemoryRegion(MemoryRegionDecl),
    ProtectionDomain(ProtectionDomainDecl),
    Channel(ChannelDecl),
    System(SystemDecl),
}

/// Memory region declaration
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegionDecl {
    pub security_label: SecurityLabel,
    pub name: String,
    pub size: Address,
    pub page_size: PageSize,
    pub phys_addr: Option<Address>,
}

/// Protection domain declaration
#[derive(Debug, Clone, Serialize)]
pub struct ProtectionDomainDecl {
    pub name: String,
    pub priority: u8,
    pub irq: Option<u16>,
    pub budget: u32,
    pub period: u32,
}

/// Channel declaration (all types)
#[derive(Debug, Clone, Serialize)]
pub struct ChannelDecl {
    pub kind: ChannelKind,
    pub name: String,
    pub pd_a: String,
    pub pd_b: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChannelKind {
    SyncUni,  // Sync Chan a --> b
    AsyncUni, // [Async] Chan a --> b
    AsyncBi,  // [Async] Chan a <-> b
}

impl fmt::Display for ChannelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChannelKind::SyncUni => write!(f, "synchronous unidirectional"),
            ChannelKind::AsyncUni => write!(f, "asynchronous unidirectional"),
            ChannelKind::AsyncBi => write!(f, "asynchronous bidirectional"),
        }
    }
}

/// System declaration
#[derive(Debug, Clone, Serialize)]
pub struct SystemDecl {
    pub pds: Vec<String>,
}

// ============================================================================
// Project AST Types (unified multi-file)
// ============================================================================

/// A parsed project — one system description plus per-PD programs
#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub system: System,
    pub programs: Vec<PdProgram>,
}

/// A program bound to its protection domain by filename convention
#[derive(Debug, Clone, Serialize)]
pub struct PdProgram {
    pub pd_name: String,
    pub program: Program,
}

// ============================================================================
// FI AST Types (Protection Domain Implementation)
// ============================================================================

/// Parsed FI module - a protection domain implementation
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    pub imports: Vec<Import>,
    pub mappings: Vec<MappingDecl>,
    pub vars: Vec<VarDecl>,
    // TODO Phase 2: events and process blocks
}

/// Import declaration
#[derive(Debug, Clone, Serialize)]
pub enum Import {
    // Import a C file with alias: import "eth.c" as eth
    CFile { path: PathBuf, alias: String },
    // Import a Rust file with alias: import "foo.rs" as foo
    RustFile { path: PathBuf, alias: String },
}

/// Mapping declaration: [High|Low] Mapping name(mem_region, "perms", cached?);
#[derive(Debug, Clone, Serialize)]
pub struct MappingDecl {
    pub security_label: SecurityLabel,
    pub name: String,
    pub mem_region: String,
    pub vaddr: Option<Address>,
    pub perms: Permission,
    pub cached: bool,
}

/// Global variable: TypeName varname;
#[derive(Debug, Clone, Serialize)]
pub struct VarDecl {
    pub type_name: Type,
    pub var_name: String,
}
