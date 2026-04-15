//! Abstract Syntax Tree type definitions for the Fiducia language.
//!
//! This module defines the AST nodes produced by the parsers for both
//! `.fis` (system description) and `.fi` (program implementation) files.

use std::fmt;
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use super::datatypes::{Address, PageSize, Permission, Type};
use super::infoflow::SecurityLabel;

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

/// Memory region declaration.
///
/// Syntax: `[High|Low] MemoryRegion name(size [, page_size] [, phys_addr]);`
///
/// ```
/// let sys = fic::parser::parse_system("High MemoryRegion secret(0x200000, 0x200000);").unwrap();
/// if let fic::parser::Declaration::MemoryRegion(mr) = &sys.declarations[0] {
///     assert_eq!(mr.name, "secret");
///     assert_eq!(mr.security_label, fic::parser::SecurityLabel::High);
/// }
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegionDecl {
    /// Information flow security label (defaults to `Low`).
    pub security_label: SecurityLabel,
    /// Region name (referenced by mappings).
    pub name: String,
    /// Total size in bytes.
    pub size: Address,
    /// Page granularity (defaults to 4KiB).
    pub page_size: PageSize,
    /// Optional fixed physical address for device MMIO.
    pub phys_addr: Option<Address>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// Protection domain declaration.
///
/// Syntax: `ProtectionDomain name(priority [, irq] [, budget [, period]]);`
///
/// ```
/// let sys = fic::parser::parse_system("ProtectionDomain driver(200, 33);").unwrap();
/// if let fic::parser::Declaration::ProtectionDomain(pd) = &sys.declarations[0] {
///     assert_eq!(pd.name, "driver");
///     assert_eq!(pd.priority, 200);
///     assert_eq!(pd.irq, Some(33));
/// }
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct ProtectionDomainDecl {
    /// Protection domain name.
    pub name: String,
    /// Scheduling priority (0–254).
    pub priority: u8,
    /// Optional hardware IRQ number.
    pub irq: Option<u16>,
    /// Scheduling budget in microseconds.
    pub budget: u32,
    /// Scheduling period in microseconds.
    pub period: u32,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// Channel declaration connecting two protection domains.
///
/// Syntax:
/// - Sync:  `Sync Chan name = pd_a --> pd_b;`
/// - Async: `[Async] Chan name = pd_a (<-> | -->) pd_b;`
///
/// ```
/// let sys = fic::parser::parse_system("Chan ch = a <-> b;").unwrap();
/// if let fic::parser::Declaration::Channel(ch) = &sys.declarations[0] {
///     assert_eq!(ch.kind, fic::parser::ChannelKind::AsyncBi);
///     assert_eq!(ch.pd_a, "a");
///     assert_eq!(ch.pd_b, "b");
/// }
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct ChannelDecl {
    /// Channel kind (sync/async, uni/bidirectional).
    pub kind: ChannelKind,
    /// Channel name.
    pub name: String,
    /// Left channel end.
    pub pd_a: String,
    /// Byte offset of `pd_a` identifier in the source.
    pub pd_a_offset: usize,
    /// Right channel end.
    pub pd_b: String,
    /// Byte offset of `pd_b` identifier in the source.
    pub pd_b_offset: usize,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// The kind of inter-PD channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ChannelKind {
    /// Synchronous unidirectional: `Sync Chan a --> b`
    SyncUni,
    /// Asynchronous unidirectional: `[Async] Chan a --> b`
    AsyncUni,
    /// Asynchronous bidirectional: `[Async] Chan a <-> b`
    AsyncBi,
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

/// System composition declaration.
///
/// Syntax: `System = pd1 ||| pd2 ||| pd3;`
///
/// Lists the protection domains that run in parallel.
#[derive(Debug, Clone, Serialize)]
pub struct SystemDecl {
    /// Protection domain names with their byte offsets in the source.
    pub pds: Vec<(String, usize)>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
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
    /// Source filename (set after parsing, used for diagnostics).
    #[serde(skip)]
    pub filename: String,
    // TODO Phase 2: events and process blocks
}

/// An import declaration referencing an external implementation file.
///
/// Syntax: `import "file.c" as alias;` or `import "file.rs" as alias;`
#[derive(Debug, Clone, Serialize)]
pub enum Import {
    /// Import a C file: `import "eth.c" as eth`
    CFile {
        /// Path to the C source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
    /// Import a Rust file: `import "foo.rs" as foo`
    RustFile {
        /// Path to the Rust source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
}

/// Memory mapping declaration.
///
/// Syntax: `[High|Low] Mapping name(mem_region [, vaddr], "perms" [, cached]);`
///
/// Maps a memory region into the protection domain's virtual address space.
#[derive(Debug, Clone, Serialize)]
pub struct MappingDecl {
    /// Information flow security label (defaults to `Low`).
    pub security_label: SecurityLabel,
    /// Mapping name.
    pub name: String,
    /// Name of the memory region to map.
    pub mem_region: String,
    /// Optional fixed virtual address.
    pub vaddr: Option<Address>,
    /// Access permissions (r, rw, rx, rwx, etc.).
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Byte offset of `mem_region` identifier in the source.
    pub mem_region_offset: usize,
    /// Byte offset of the vaddr value (or closing paren if absent).
    pub vaddr_offset: usize,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// Global variable declaration.
///
/// Syntax: `TypeName varname;`
#[derive(Debug, Clone, Serialize)]
pub struct VarDecl {
    /// The variable's type.
    pub type_name: Type,
    /// The variable's name.
    pub var_name: String,
}

/// Which field of a mapping is referenced in a constructor assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarField {
    /// Virtual base address of the mapping.
    Vaddr,
    /// Physical base address of the underlying memory region.
    Paddr,
    /// Size in bytes of the underlying memory region.
    Size,
}

/// Right-hand side of a constructor assignment.
#[derive(Debug, Clone, Serialize)]
pub enum AssignRhs {
    /// `mapping_name.vaddr` / `.paddr` / `.size` — lowered to a SDF `setvar`.
    MappingField {
        /// Name of the mapping being accessed.
        mapping: String,
        /// Which address/size field is referenced.
        field: VarField,
    },
    /// Complex or unrecognised expression — parsed but not lowered.
    Opaque,
}

/// One assignment inside the `(): { ... }` constructor block.
///
/// Syntax: `var = mapping.vaddr;`
///
/// Assignments whose RHS is a direct mapping field (`vaddr`, `paddr`, `size`)
/// are lowered to SDF [`setvar`] entries so the Microkit loader can patch the
/// named ELF symbol at boot time.  All other assignments (e.g. arithmetic
/// expressions) are captured as [`AssignRhs::Opaque`] and remain as runtime
/// initialisation code in the generated C/Rust implementation.
///
/// [`setvar`]: https://trustworthy.systems/projects/microkit/manual.html
///
/// # Example
///
/// ```
/// let prog = fic::parser::parse_program(r#"
/// Mapping reg(mr, 0x1000, "rw");
/// (): {
///     base = reg.vaddr;
///     sz   = reg.size;
/// }
/// "#).unwrap();
/// assert_eq!(prog.constructor.len(), 2);
/// assert_eq!(prog.constructor[0].var, "base");
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct ConstructorAssign {
    /// ELF symbol name to patch.
    pub var: String,
    /// Right-hand side expression.
    pub rhs: AssignRhs,
    /// Byte span of this statement in the source.
    pub span: Range<usize>,
}
