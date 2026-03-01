//! Lowering pass — converts a parsed AST into the SDF intermediate representation.
//!
//! Takes a [`System`] AST (from parsing a `.fis` file) and produces an [`SDF`]
//! IR that can be serialized to XML by the [`xml`](crate::xml) module.
//!
//! # Example
//!
//! ```
//! let system = fic::parser::parse_system(r#"
//!     MemoryRegion buf(0x1000);
//!     ProtectionDomain pd1(100);
//!     ProtectionDomain pd2(200);
//!     Chan ch = pd1 <-> pd2;
//!     System = pd1 ||| pd2;
//! "#).unwrap();
//!
//! let sdf = fic::lower::lower(&system);
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::path::Path;

use crate::parser::allocator::ChannelIdAllocator;
use crate::parser::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, ProtectionDomainDecl, System,
};
use microkit_tool::sdf::{
    Channel, ChannelEnd, CpuCore, ProtectionDomain, SysIrq, SysMemoryRegion, SysMemoryRegionPaddr,
    SystemDescription, PD_DEFAULT_STACK_SIZE,
};
use microkit_tool::sel4::{Config, PageSize};

/// Lower a parsed [`System`] AST to the [`SDF`] IR.
///
/// Converts each declaration type:
/// - `MemoryRegion` -> computes `page_count` from `size / page_size`
/// - `ProtectionDomain` -> generates `program_image` as `{name}.elf`
/// - `Channel` -> allocates per-PD channel IDs, sets `pp` for sync channels
/// - `System` -> ignored (informational; PDs are already added individually)
pub fn lower(config: &Config, system: &System) -> SystemDescription {
    let mut system_description: SystemDescription = SystemDescription {
        protection_domains: Vec::new(),
        memory_regions: Vec::new(),
        channels: Vec::new(),
    };
    let mut channel_id_allocator = ChannelIdAllocator::new();

    for decl in &system.declarations {
        match decl {
            Declaration::MemoryRegion(mr) => {
                lower_memory_region(config, &mut system_description, mr);
            }
            Declaration::ProtectionDomain(pd) => {
                lower_protection_domain(&mut system_description, pd);
            }
            Declaration::Channel(ch) => {
                lower_channel(&mut system_description, &mut channel_id_allocator, ch);
            }
            Declaration::System(_) => {
                // System declaration is informational; PDs are already added
            }
        }
    }

    system_description
}

fn lower_memory_region(
    config: &Config,
    system_description: &mut SystemDescription,
    decl: &MemoryRegionDecl,
) {
    let phys_addr = match decl.phys_addr {
        Some(a) => SysMemoryRegionPaddr::Specified(a.value()),
        None => SysMemoryRegionPaddr::Unspecified,
    };
    let mr = SysMemoryRegion::new(
        config,
        decl.name.clone(),
        decl.size.value(),
        Some((decl.page_size as u64).into()),
        phys_addr,
        None,
        microkit_tool::sdf::SysMemoryRegionKind::User,
    );
    system_description.memory_regions.push(mr);
}

fn lower_protection_domain(sdf: &mut SystemDescription, decl: &ProtectionDomainDecl) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Some(Path::new(&program_name).to_path_buf());

    let pd = ProtectionDomain::new(
        None,
        decl.name.clone(),
        decl.priority,
        decl.budget as u64,
        decl.period as u64,
        false,
        PD_DEFAULT_STACK_SIZE,
        false,
        CpuCore(0),
        program_image.unwrap(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        Vec::new(),
        false,
        None,
        None,
        None,
    );

    sdf.protection_domains.push(pd);
}

fn lower_channel(
    sdf: &mut SystemDescription,
    allocator: &mut ChannelIdAllocator,
    decl: &ChannelDecl,
) {
    let id_a = allocator.allocate_for_pd(&decl.pd_a).unwrap_or(0);
    let id_b = allocator.allocate_for_pd(&decl.pd_b).unwrap_or(0);

    let is_sync = matches!(decl.kind, ChannelKind::SyncUni);
    let pd_a_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.pd_a)
        .unwrap();
    let pd_b_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.pd_b)
        .unwrap();
    let channel = Channel {
        end_a: ChannelEnd {
            pd: pd_a_id,
            id: id_a as u64,
            pp: is_sync,
            notify: true,
            setvar_id: None,
        },
        end_b: ChannelEnd {
            pd: pd_b_id,
            id: id_b as u64,
            pp: is_sync,
            notify: true,
            setvar_id: None,
        },
    };

    sdf.channels.push(channel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::init_config, parser::parse_system};

    #[test]
    fn test_lower_memory_region() {
        // Format: secLabel? MemoryRegion name(size (,pagesize)? (, physAddr)?);
        // Size 0xa000 with default page_size (0x1000) = 10 pages
        let input = "Low MemoryRegion mr1(0x1000);";
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let system = lower(&config, &program);

        assert_eq!(system.memory_regions.len(), 1);
        assert_eq!(system.memory_regions[0].name, "mr1");
        assert_eq!(system.memory_regions[0].page_count, 1);
    }

    #[test]
    fn test_lower_protection_domain() {
        // Format: ProtectionDomain name(priority, irq, budget, period);
        let input = "ProtectionDomain pd1(100, 32, 1000, 100000);";
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let system = lower(&config, &program);

        assert_eq!(system.protection_domains.len(), 1);
        assert_eq!(system.protection_domains[0].name, "pd1");
        assert_eq!(system.protection_domains[0].priority, 100);
        assert_eq!(system.protection_domains[0].budget, 1000);
        assert_eq!(system.protection_domains[0].period, 100000);
    }

    #[test]
    fn test_lower_channel() {
        let input = r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Chan ch1 = pd1 <-> pd2;
"#;
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let system = lower(&config, &program);

        assert_eq!(system.protection_domains.len(), 2);
        assert_eq!(system.channels.len(), 1);
        assert_eq!(system.channels[0].end_a.pd, 0);
        assert_eq!(system.channels[0].end_b.pd, 1);
    }

    #[test]
    fn test_lower_sync_channel() {
        let input = r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Sync Chan ch1 = pd1 --> pd2;
"#;
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let system = lower(&config, &program);

        assert_eq!(system.channels.len(), 1);
        assert!(
            system.channels[0].end_a.pp,
            "Sync channel should have pp=true"
        );
        assert!(
            system.channels[0].end_b.pp,
            "Sync channel should have pp=true"
        );
    }
}
