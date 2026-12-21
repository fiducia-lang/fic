//! `.fis` system description AST nodes: the [`System`] and its memory
//! regions, protection domains, and system composition.

use serde::Serialize;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use crate::ast;
use crate::tyast::data::StructDecl;
use crate::typ::scope::Scope;
use crate::typ::typ::{Address, StructTy};

use super::channel::ChannelDecl;
use super::data::ConstDecl;
use super::infoflow::SecurityLabel;

/// A parsed `.fis` system description.
///
/// Produced by [`crate::parser::parse_system`].
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.protection_domains.len(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct System {
    /// Struct type declarations (the data layer), in source order.
    pub structs: Vec<StructDecl>,
    /// Constant declarations (the data layer), in source order.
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
    pub system: Option<SystemDecl>,
    /// Source filename (set after parsing, used for diagnostics).
    pub filename: String,
}

impl From<ast::System> for System {
    fn from(value: ast::System) -> Self {
        Self {
            structs: value.structs.iter().map(|s| s.clone().into()).collect(),
            consts: value.consts.iter().map(|c| c.clone().into()).collect(),
            memory_regions: value
                .memory_regions
                .iter()
                .map(|m| m.clone().into())
                .collect(),
            protection_domains: value
                .protection_domains
                .iter()
                .map(|p| p.clone().into())
                .collect(),
            channels: value.channels.iter().map(|c| c.clone().into()).collect(),
            system: value.system.map(|s| s.into()),
            filename: value.filename,
        }
    }
}

#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageSize {
    /// 4 KiB page.
    #[default]
    Small = 0x1000,
    /// 2 MiB large page.
    Large = 0x0020_0000,
}

impl From<ast::PageSize> for PageSize {
    fn from(value: ast::PageSize) -> Self {
        match value {
            ast::PageSize::Small => PageSize::Small,
            ast::PageSize::Large => PageSize::Large,
        }
    }
}

/// Memory region declaration.
///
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
///
/// Language reference: [Memory Region Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/memory-regions.html).
#[derive(Debug, Clone)]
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

impl From<ast::MemoryRegionDecl> for MemoryRegionDecl {
    fn from(value: ast::MemoryRegionDecl) -> Self {
        Self {
            security_label: value.security_label.into(),
            name: value.name,
            size: value.size.into(),
            page_size: value.page_size.into(),
            phys_addr: value.phys_addr.map(|a| a.into()),
            span: value.span,
        }
    }
}

/// Protection domain declaration.
///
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
///
/// Language reference: [Protection Domain Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/protection-domains.html).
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
    /// The `.fi` implementing it, `<name>.fi` beside the `.fis`: set by the
    /// front end as it binds the system to its programs, empty straight
    /// from the parser.
    #[serde(skip)]
    pub fi: PathBuf,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl From<ast::ProtectionDomainDecl> for ProtectionDomainDecl {
    fn from(value: ast::ProtectionDomainDecl) -> Self {
        ProtectionDomainDecl {
            name: value.name,
            priority: value.priority,
            irq: value.irq,
            budget: value.budget,
            period: value.period,
            fi: value.fi,
            span: value.span,
        }
    }
}

/// System composition declaration.
///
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
///
/// Language reference: [System composition](https://fiducia-lang.github.io/docs/lang-spec/system/protection-domains.html#system-composition).
#[derive(Debug, Clone, Serialize)]
pub struct SystemDecl {
    /// Protection domain names with their byte offsets in the source.
    pub pds: Vec<(String, usize)>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl From<ast::SystemDecl> for SystemDecl {
    fn from(value: ast::SystemDecl) -> Self {
        SystemDecl {
            pds: value.pds,
            span: value.span,
        }
    }
}

impl ProtectionDomainDecl {
    /// Default scheduling budget in microseconds, used when omitted in the `.fis` declaration.
    ///
    /// Period has no fixed default — it defaults to whatever budget is set to.
    pub const DEFAULT_BUDGET: u32 = 1_000;
}

impl Display for ProtectionDomainDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "priority: {}, budget: {}us, period: {}us",
            self.priority, self.budget, self.period
        )?;
        if let Some(irq) = self.irq {
            write!(f, ", irq: {irq}")?;
        }
        Ok(())
    }
}
