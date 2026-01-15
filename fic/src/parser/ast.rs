//! AST type definitions for the Fiducia language
//!
//! This module defines the Abstract Syntax Tree nodes produced by the parsers.

use super::infoflow::SecurityLabel;

// ============================================================================
// FIS AST Types (System Description)
// ============================================================================

/// Parsed FIS program - a collection of declarations
#[derive(Debug, Clone)]
pub struct System {
    pub declarations: Vec<Declaration>,
}

/// A declaration in the FIS program
#[derive(Debug, Clone)]
pub enum Declaration {
    MemoryRegion(MemoryRegionDecl),
    ProtectionDomain(ProtectionDomainDecl),
    Channel(ChannelDecl),
    System(SystemDecl),
}

/// Memory region declaration
#[derive(Debug, Clone)]
pub struct MemoryRegionDecl {
    pub security_label: SecurityLabel,
    pub name: String,
    pub page_count: u64,
    pub page_size: Option<u64>,
    pub phys_addr: Option<u64>,
}

/// Protection domain declaration
#[derive(Debug, Clone)]
pub struct ProtectionDomainDecl {
    pub name: String,
    pub priority: u32,
    pub irq: u32,
    pub budget: Option<u32>,
    pub period: Option<u32>,
}

/// Channel declaration (all types)
#[derive(Debug, Clone)]
pub struct ChannelDecl {
    pub kind: ChannelKind,
    pub name: String,
    pub pd_a: String,
    pub pd_b: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    SyncUni,  // Sync Chan a --> b
    AsyncUni, // [Async] Chan a --> b
    AsyncBi,  // [Async] Chan a <-> b
}

/// System declaration
#[derive(Debug, Clone)]
pub struct SystemDecl {
    pub pds: Vec<String>,
}

// ============================================================================
// FI AST Types (Protection Domain Implementation)
// ============================================================================

/// Parsed FI module - a protection domain implementation
#[derive(Debug, Clone)]
pub struct Program {
    pub imports: Vec<Import>,
    pub mappings: Vec<MappingDecl>,
    pub irqs: Vec<IrqDecl>,
    pub extern_vars: Vec<ExternVarDecl>,
    // TODO Phase 2: events and process blocks
}

/// Import declaration
#[derive(Debug, Clone)]
pub enum Import {
    /// Import a C file with alias: import "eth.c" as eth
    CFile { path: String, alias: String },
    /// Import a FIS file: import "datadiode.fis"
    FisFile { path: String },
}

/// Mapping declaration: [High|Low] Mapping name(&mem_region, "perms", cached?);
#[derive(Debug, Clone)]
pub struct MappingDecl {
    pub security_label: SecurityLabel,
    pub name: String,
    pub mem_region_ref: String,
    pub perms: String,
    pub cached: Option<bool>,
}

/// IRQ declaration: irq(number);
#[derive(Debug, Clone)]
pub struct IrqDecl {
    pub number: u64,
}

/// External struct variable: [High|Low] extern struct TypeName varname;
#[derive(Debug, Clone)]
pub struct ExternVarDecl {
    pub security_label: SecurityLabel,
    pub type_name: String,
    pub var_name: String,
}
