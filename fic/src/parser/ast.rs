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
/// <!-- spec-begin: MemoryRegion Declaration -->
/// ## `MemoryRegion` Declaration (`.fis`)
///
/// Declares a shared memory region available for mapping into one or more protection domains.
///
/// ```text
/// [High|Low] MemoryRegion name(size [, pageSize] [, physAddr]);
/// ```
///
/// | Parameter  | Type | Required | Description |
/// |------------|------|----------|-------------|
/// | `size`     | hex  | yes      | Total size in bytes; must be a multiple of `pageSize` |
/// | `pageSize` | hex  | no       | `0x1000` (4 KiB, default) or `0x200000` (2 MiB); use `,` to skip and still provide `physAddr` |
/// | `physAddr` | hex  | no       | Fixed physical address for MMIO; must be page-aligned |
///
/// ```text
/// MemoryRegion buf(0x1000);                        // 4 KiB, Low
/// High MemoryRegion secret(0x200000, 0x200000);    // 2 MiB large page, High
/// MemoryRegion mmio(0x1000, 0x1000, 0xFE00_0000);  // MMIO at fixed phys addr
/// MemoryRegion dev(0x1000, , 0xFE00_0000);         // skip pageSize (default 4 KiB)
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: ProtectionDomain Declaration -->
/// ## `ProtectionDomain` Declaration (`.fis`)
///
/// Declares an isolated execution domain (seL4 protection domain).
///
/// ```text
/// ProtectionDomain name(priority [, irq [, budget [, period]]]);
/// ```
///
/// | Parameter  | Type    | Required | Default  | Description |
/// |------------|---------|----------|----------|-------------|
/// | `priority` | decimal | yes      | —        | Scheduling priority, 0–254 |
/// | `irq`      | decimal | no       | none     | Hardware interrupt number |
/// | `budget`   | decimal | no       | 1000     | Scheduling budget in microseconds |
/// | `period`   | decimal | no       | = budget | Scheduling period in microseconds |
///
/// Any parameter except `priority` can be skipped by leaving its position empty
/// (consecutive commas), allowing later parameters to be set without earlier ones:
///
/// ```text
/// ProtectionDomain pd(100);                  // priority only
/// ProtectionDomain driver(200, 33);          // priority + IRQ
/// ProtectionDomain rt(250, 10, 500, 2000);   // all four
/// ProtectionDomain pd(100, , 500);           // skip IRQ, set budget
/// ProtectionDomain pd(100, , , 2000);        // skip IRQ and budget, set period
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: Channel Declaration -->
/// ## `Chan` Declaration (`.fis`)
///
/// Declares a communication channel between two protection domains.
/// Three forms are available:
///
/// | Form | Syntax | Direction | Delivery |
/// |------|--------|-----------|---------|
/// | Async bidirectional | `[Async] Chan name = pdA <-> pdB;` | both ways | async notify |
/// | Async unidirectional | `[Async] Chan name = pdA --> pdB;` | A → B only | async notify |
/// | Sync unidirectional | `Sync Chan name = pdA --> pdB;` | A → B only | sync call/reply |
///
/// The `Async` keyword is optional for async channels; `Chan` without `Sync` is always async.
/// The trailing `;` is optional.
///
/// ```text
/// Chan link = client <-> server;       // async bidirectional
/// Chan tx = producer --> consumer;     // async unidirectional
/// Async Chan out = sender --> recv;    // explicit async keyword
/// Sync Chan rpc = caller --> handler;  // synchronous call
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: System Declaration -->
/// ## `System` Declaration (`.fis`)
///
/// Lists the protection domains that run in parallel.
/// Every PD name referenced here must be declared with `ProtectionDomain`.
///
/// ```text
/// System = pd1 ||| pd2 ||| pd3;
/// ```
///
/// At least one PD is required. The `|||` operator is the parallel composition operator.
///
/// ```text
/// System = eth_outer ||| dd ||| eth_inner;
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: Import Declaration -->
/// ## `import` Declaration (`.fi`)
///
/// Imports an external C or Rust source file and binds it to a local alias.
///
/// ```text
/// import "path/to/file.c"  as alias;
/// import "path/to/file.rs" as alias;
/// ```
///
/// Only `.c` and `.rs` extensions are accepted.
/// The alias is used to call functions from the imported file at runtime.
///
/// ```text
/// import "eth.c"    as eth;
/// import "driver.rs" as drv;
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: Mapping Declaration -->
/// ## `Mapping` Declaration (`.fi`)
///
/// Maps a declared memory region into this protection domain's virtual address space.
///
/// ```text
/// [High|Low] Mapping name(memRegion [, vaddr], "perms" [, cached]);
/// ```
///
/// | Parameter   | Type    | Required | Default | Description |
/// |-------------|---------|----------|---------|-------------|
/// | `memRegion` | ident   | yes      | —       | Name of a `MemoryRegion` declared in the `.fis` file |
/// | `vaddr`     | hex     | no       | auto    | Virtual address; auto-allocated if omitted |
/// | `"perms"`   | string  | yes      | —       | Permission string: `"r"`, `"rw"`, `"rx"`, `"rwx"`, `"x"`, `"wx"` |
/// | `cached`    | bool    | no       | false   | Whether the mapping uses the CPU cache |
///
/// The security label must be ≥ the mapped region's label (no `High`→`Low` downgrade).
///
/// ```text
/// Mapping ring_buf(ring_buffer_outer, 0x3_000_000, "rw");         // fixed vaddr
/// Mapping pkt_buf(packet_buffer_outer, "rw", true);               // auto vaddr, cached
/// High Mapping secret(high_region, "r");                          // High mapping
/// Low  Mapping io(mmio_region, 0x2_000_000, "rw", false);        // uncached MMIO
/// ```
/// <!-- spec-end -->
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
/// <!-- spec-begin: Constructor Block -->
/// ## Constructor Block (`.fi`)
///
/// The optional constructor block runs once at boot time to initialise global variables.
///
/// ```text
/// (): {
///     varName = mapping.vaddr;
///     varName = mapping.paddr;
///     varName = mapping.size;
///     varName = <expr>;        // opaque — arbitrary runtime expression
/// }
/// ```
///
/// Assignments whose right-hand side is exactly `mapping.field` (with no arithmetic)
/// are lowered to SDF `setvar` entries — the Microkit loader patches the named ELF
/// symbol before the PD starts, so the variable holds the correct address at `main()`.
///
/// | Field          | Value |
/// |----------------|-------|
/// | `mapping.vaddr` | virtual base address of the mapping |
/// | `mapping.paddr` | physical base address of the underlying region |
/// | `mapping.size`  | size in bytes of the underlying region |
///
/// Any expression beyond a bare field access (e.g. `buf.vaddr + offset`) is treated
/// as **opaque** — it is not emitted as a `setvar` and must be handled by the PD's
/// own initialisation code.
///
/// ```text
/// (): {
///     ring_base  = ring_buf.vaddr;              // setvar
///     ring_phys  = ring_buf.paddr;              // setvar
///     ring_size  = ring_buf.size;               // setvar
///     tbd        = ring_buf.vaddr + 0x400;      // opaque — runtime only
/// }
/// ```
/// <!-- spec-end -->
#[derive(Debug, Clone, Serialize)]
pub struct ConstructorAssign {
    /// ELF symbol name to patch.
    pub var: String,
    /// Right-hand side expression.
    pub rhs: AssignRhs,
    /// Byte span of this statement in the source.
    pub span: Range<usize>,
}
