//! Internal representation (IR) for seL4 Microkit system descriptions.
//!
//! These types mirror the [System Description Format (SDF)](https://trustworthy.systems/projects/microkit/)
//! XML schema. The [lowering pass](lower) converts a parsed [`Fiducia`](crate::ast::Fiducia)
//! into this IR; the [XML writer](crate::emit::xml) serializes it to SDF XML (`--emit=sdf`).

use crate::ast::{ChannelDecl, ChannelKind, Fiducia, PageSize, Permission};
use crate::codegen::allocate_channel_and_irq_ids;
use crate::error::Diagnostics;
use crate::pass::materialize::VaddrLayout;
use serde::{Deserialize, Serialize};

/// IRQ trigger type (edge-triggered or level-triggered).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum IrqTrigger {
    /// Edge-triggered interrupt.
    Edge,
    /// Level-triggered interrupt (default).
    #[default]
    Level,
}

/// Variable kind for `setvar` entries in a protection domain.
///
/// Setvars let the Microkit loader patch symbols in ELF images with
/// addresses and sizes determined at build time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VarKind {
    /// Virtual address of a mapped region.
    VAddr,
    /// Size of a mapped region.
    Size,
    /// Physical address of a memory region.
    PAddr,
}

impl VarKind {
    /// Parse a var kind string (case-insensitive).
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "vaddr" => Ok(VarKind::VAddr),
            "size" => Ok(VarKind::Size),
            "paddr" => Ok(VarKind::PAddr),
            _ => Err(format!("Invalid var kind: {s}")),
        }
    }

    /// Return the canonical string representation.
    pub fn as_str(&self) -> &'static str {
        match self {
            VarKind::VAddr => "vaddr",
            VarKind::Size => "size",
            VarKind::PAddr => "paddr",
        }
    }
}

/// A shared memory region in the system.
///
/// Defined at system level and referenced by protection domain mappings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryRegion {
    /// Region name (unique within the system).
    pub name: String,
    /// Number of pages.
    pub page_count: u64,
    /// Page granularity.
    pub page_size: PageSize,
    /// Optional fixed physical address (for device MMIO).
    pub phys_addr: Option<u64>,
}

impl MemoryRegion {
    /// Create a new memory region.
    pub fn new(name: String, page_count: u64, page_size: PageSize, phys_addr: Option<u64>) -> Self {
        Self {
            name,
            page_count,
            page_size,
            phys_addr,
        }
    }

    /// Calculate total size in bytes (`page_count * page_size`).
    pub fn size(&self) -> u64 {
        self.page_count * self.page_size.value()
    }
}

/// A memory mapping within a protection domain.
///
/// Maps a [`MemoryRegion`] into the PD's virtual address space with
/// specified permissions and caching behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mapping {
    /// Memory region name (reference).
    pub mr: String,
    /// Virtual address where the region is mapped.
    pub vaddr: u64,
    /// Access permissions.
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
}

/// A hardware IRQ bound to a protection domain.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Irq {
    /// Hardware IRQ number.
    pub irq: u32,
    /// Channel ID for the IRQ notification.
    pub id: u32,
    /// Trigger type (edge or level).
    pub trigger: IrqTrigger,
}

/// A kernel-patched variable (`setvar`) in a protection domain's ELF image.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetVar {
    /// Symbol name in the ELF image.
    pub symbol: String,
    /// Memory region reference.
    pub mr: String,
    /// What value to patch (vaddr, size, or paddr).
    pub kind: VarKind,
}

/// One end of an inter-PD channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelEnd {
    /// Protection domain name.
    pub pd: String,
    /// Channel ID within this PD.
    pub id: u32,
    /// Whether this end uses the protected procedure call mechanism.
    pub pp: bool,
}

/// An inter-PD communication channel.
///
/// Connects two protection domains, each with their own channel ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    /// First endpoint.
    pub end_a: ChannelEnd,
    /// Second endpoint.
    pub end_b: ChannelEnd,
}

/// A protection domain (PD) — an isolated execution compartment.
///
/// Contains a program image, memory mappings, IRQs, and setvars.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtectionDomain {
    /// PD name (unique within the system).
    pub name: String,
    /// Scheduling priority.
    pub priority: u32,
    /// Path to the program ELF image.
    pub program_image: String,
    /// Scheduling budget in microseconds.
    pub budget: u32,
    /// Scheduling period in microseconds.
    pub period: u32,
    /// Stack size in bytes.
    pub stack_size: u64,
    /// Memory mappings.
    pub maps: Vec<Mapping>,
    /// Bound hardware IRQs.
    pub irqs: Vec<Irq>,
    /// Kernel-patched variables.
    pub setvars: Vec<SetVar>,
}

impl ProtectionDomain {
    /// Create a new protection domain with default stack size (4 KiB).
    pub fn new(
        name: String,
        priority: u32,
        program_image: String,
        budget: u32,
        period: u32,
    ) -> Self {
        Self {
            name,
            priority,
            program_image,
            budget,
            period,
            stack_size: 4096,
            maps: Vec::new(),
            irqs: Vec::new(),
            setvars: Vec::new(),
        }
    }

    /// Maximum usable virtual address (`user_top - stack_size`).
    pub fn max_vaddr(&self, user_top: u64) -> u64 {
        user_top - self.stack_size
    }
}

/// The top-level System Description Format (SDF) structure.
///
/// Contains all memory regions, protection domains, and channels
/// that make up a Microkit system.
///
/// ```
/// let sdf = fic::emit::sdf::SDF::new();
/// assert!(sdf.memory_regions.is_empty());
/// assert!(sdf.protection_domains.is_empty());
/// assert!(sdf.channels.is_empty());
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SDF {
    /// Shared memory regions.
    pub memory_regions: Vec<MemoryRegion>,
    /// Protection domains.
    pub protection_domains: Vec<ProtectionDomain>,
    /// Inter-PD channels.
    pub channels: Vec<Channel>,
}

impl SDF {
    /// Create an empty SDF.
    pub fn new() -> Self {
        Self {
            memory_regions: Vec::new(),
            protection_domains: Vec::new(),
            channels: Vec::new(),
        }
    }
}

impl Default for SDF {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_page_size_value() {
        assert_eq!(PageSize::Small.value(), 0x1000);
        assert_eq!(PageSize::Large.value(), 0x200000);
    }

    #[test]
    fn test_page_size_from_address() {
        use crate::ast::Address;
        assert_eq!(
            PageSize::try_from(Address::new(0x1000)),
            Ok(PageSize::Small)
        );
        assert_eq!(
            PageSize::try_from(Address::new(0x200000)),
            Ok(PageSize::Large)
        );
        assert!(PageSize::try_from(Address::new(0x2000)).is_err());
    }

    #[test]
    fn test_permission_from_str() {
        assert_eq!(Permission::from_str("r").unwrap(), Permission::R);
        assert_eq!(Permission::from_str("RW").unwrap(), Permission::RW);
        assert_eq!(Permission::from_str("rx").unwrap(), Permission::RX);
        assert!(Permission::from_str("invalid").is_err());
    }

    #[test]
    fn test_memory_region_size() {
        let mr = MemoryRegion::new("test".to_string(), 10, PageSize::Small, None);
        assert_eq!(mr.size(), 10 * 0x1000);

        let mr_large = MemoryRegion::new("test2".to_string(), 5, PageSize::Large, None);
        assert_eq!(mr_large.size(), 5 * 0x200000);
    }

    #[test]
    fn test_protection_domain_max_vaddr() {
        let pd = ProtectionDomain::new("test".to_string(), 100, "test.elf".to_string(), 1000, 1000);
        const USER_TOP: u64 = 0x80000000;
        assert_eq!(pd.max_vaddr(USER_TOP), USER_TOP - 4096);
    }

    #[test]
    fn buffer_region_mapped_into_both_endpoints() {
        use crate::parser::parse_system;
        use crate::pass::materialize::materialize;
        use crate::pass::resolve::resolve;

        let system = parse_system(
            "MemoryRegion ring(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan c = a --> b via ring;",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&fiducia, &layout).unwrap();

        for pd in &sdf.protection_domains {
            let map = pd
                .maps
                .iter()
                .find(|m| m.mr == "ring")
                .unwrap_or_else(|| panic!("{}: buffer region not mapped", pd.name));
            assert_eq!(map.perms, Permission::RW);
        }
    }
}

/// Lower a parsed [`Fiducia`] to the [`SDF`] IR, using vaddrs already
/// resolved by [`materialize`](crate::pass::materialize::materialize) and
/// channel/IRQ ids allocated here (via the same
/// [`allocate_channel_and_irq_ids`](crate::codegen::allocate_channel_and_irq_ids)
/// helper `codegen::lower` uses, so both SDF-shaped backends allocate
/// identically).
///
/// Config-free — does not require `MICROKIT_SDK`. The result can be
/// serialised to SDF XML via [`crate::emit::xml::write_system_xml`]
/// or inspected with `--emit=sdf`.
pub fn lower(fiducia: &Fiducia, layout: &VaddrLayout) -> Result<SDF, Diagnostics> {
    let (channel_ids, irq_ids) = allocate_channel_and_irq_ids(fiducia)?;

    let mut sdf = SDF::new();

    for mr in &fiducia.system.memory_regions {
        let page_count = mr.size.value() / mr.page_size.value();
        let phys_addr = mr.phys_addr.map(|a| a.value());
        sdf.memory_regions.push(MemoryRegion::new(
            mr.name.clone(),
            page_count,
            mr.page_size,
            phys_addr,
        ));
    }
    for pd in &fiducia.system.protection_domains {
        let mut sdf_pd = ProtectionDomain::new(
            pd.name.clone(),
            u32::from(pd.priority),
            format!("{}.elf", pd.name),
            pd.budget,
            pd.period,
        );
        if let (Some(irq), Some(&id)) = (pd.irq, irq_ids.get(pd.name.as_str())) {
            sdf_pd.irqs.push(Irq {
                irq: u32::from(irq),
                id,
                trigger: IrqTrigger::Level,
            });
        }
        sdf.protection_domains.push(sdf_pd);
    }
    for (ch, &(id_a, id_b)) in fiducia.system.channels.iter().zip(&channel_ids) {
        lower_channel(&mut sdf, ch, id_a, id_b);
    }
    for program in &fiducia.programs {
        let pd = sdf
            .protection_domains
            .iter_mut()
            .find(|p| p.name == program.pd_name);
        if let Some(pd) = pd {
            for mapping in &program.program.mappings {
                if let Some(&vaddr) = layout
                    .mapping_vaddrs
                    .get(&(program.pd_name.as_str(), mapping.name.as_str()))
                {
                    pd.maps.push(Mapping {
                        mr: mapping.mem_region.clone(),
                        vaddr,
                        perms: mapping.perms,
                        cached: mapping.cached,
                    });
                }
            }
        }
    }
    // Channel-buffer regions are implicitly mapped into both endpoint PDs
    // (#239), rw: the receive path also writes (slot flags clear on read).
    for ch in &fiducia.system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        for pd_name in [ch.sender.as_str(), ch.receiver.as_str()] {
            let Some(&vaddr) = layout.buffer_vaddrs.get(&(pd_name, buffer.region.as_str())) else {
                continue;
            };
            let Some(pd) = sdf
                .protection_domains
                .iter_mut()
                .find(|p| p.name == pd_name)
            else {
                continue;
            };
            // A self-loop channel visits the PD twice; map once.
            if pd.maps.iter().any(|m| m.mr == buffer.region) {
                continue;
            }
            pd.maps.push(Mapping {
                mr: buffer.region.clone(),
                vaddr,
                perms: Permission::RW,
                cached: true,
            });
        }
    }
    Ok(sdf)
}

fn lower_channel(sdf: &mut SDF, ch: &ChannelDecl, id_a: u32, id_b: u32) {
    let is_sync = matches!(ch.kind, ChannelKind::SyncUni);
    sdf.channels.push(Channel {
        end_a: ChannelEnd {
            pd: ch.sender.clone(),
            id: id_a,
            pp: is_sync,
        },
        end_b: ChannelEnd {
            pd: ch.receiver.clone(),
            id: id_b,
            pp: is_sync,
        },
    });
}
