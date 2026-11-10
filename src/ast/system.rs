//! `.fis` system description AST nodes: the [`System`] and its memory
//! regions, protection domains, and system composition.

use serde::Serialize;
use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use super::channel::ChannelDecl;
use super::data::{ConstDecl, StructDecl};
use super::infoflow::SecurityLabel;
use super::types::{Address, PageSize};

/// A parsed `.fis` system description.
///
/// Produced by [`crate::parser::parse_system`].
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.protection_domains.len(), 1);
/// ```
#[derive(Debug, Clone, Serialize)]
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
    #[serde(skip)]
    pub filename: String,
}

/// A memory region, `[High|Low] MemoryRegion name(size [, pageSize] [, physAddr]);`.
///
/// The language reference has its fields and rules:
/// [Memory Region Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/memory-regions.html).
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

/// A protection domain, `ProtectionDomain name(priority [, irq [, budget [, period]]]);`.
///
/// The language reference has its fields and rules:
/// [Protection Domain Declarations](https://fiducia-lang.github.io/docs/lang-spec/system/protection-domains.html).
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

/// The system composition, `System = pd1 ||| pd2 ||| …;`: the PDs that run.
///
/// The language reference:
/// [System composition](https://fiducia-lang.github.io/docs/lang-spec/system/protection-domains.html#system-composition).
#[derive(Debug, Clone, Serialize)]
pub struct SystemDecl {
    /// Protection domain names with their byte offsets in the source.
    pub pds: Vec<(String, usize)>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl ProtectionDomainDecl {
    /// Default scheduling budget in microseconds, used when omitted in the `.fis` declaration.
    ///
    /// Period has no fixed default — it defaults to whatever budget is set to.
    pub const DEFAULT_BUDGET: u32 = 1_000;
}

impl Display for MemoryRegionDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "security: {}, size: {}, page size: {}",
            self.security_label, self.size, self.page_size
        )?;
        if let Some(phys) = &self.phys_addr {
            write!(f, ", phys addr: {phys}")?;
        }
        Ok(())
    }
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
