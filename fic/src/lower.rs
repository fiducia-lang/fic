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
//! let fiducia = fic::parser::ast::Fiducia {system, programs: Vec::new()};
//! let config = fic::config::init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
//!
//! let sdf = fic::lower::lower(&config, &fiducia);
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::path::Path;

use crate::parser::allocator::ChannelIdAllocator;
use crate::parser::{
    ChannelDecl, ChannelKind, Declaration, Fiducia, MappingDecl, MemoryRegionDecl, PdProgram,
    ProtectionDomainDecl,
};
use crate::sdf::{
    Channel as SdfChannel, ChannelEnd as SdfChannelEnd, Irq as SdfIrq, IrqTrigger,
    Mapping as SdfMapping, MemoryRegion as SdfMemoryRegion, ProtectionDomain as SdfPD, SDF,
};
use microkit_tool::sdf::{
    Channel, ChannelEnd, CpuCore, ProtectionDomain, SysIrq, SysMap, SysMemoryRegion,
    SysMemoryRegionPaddr, SystemDescription, PD_DEFAULT_STACK_SIZE,
};
use microkit_tool::sel4::{ArmRiscvIrqTrigger, Config};

/// Lower a parsed [`System`] AST to the [`SDF`] IR.
///
/// Converts each declaration type:
/// - `MemoryRegion` -> computes `page_count` from `size / page_size`
/// - `ProtectionDomain` -> generates `program_image` as `{name}.elf`
/// - `Channel` -> allocates per-PD channel IDs, sets `pp` for sync channels
/// - `System` -> ignored (informational; PDs are already added individually)
pub fn lower(config: &Config, fiducia: &Fiducia) -> SystemDescription {
    let mut system_description: SystemDescription = SystemDescription {
        protection_domains: Vec::new(),
        memory_regions: Vec::new(),
        channels: Vec::new(),
    };
    let mut channel_id_allocator = ChannelIdAllocator::new();

    for decl in &fiducia.system.declarations {
        match decl {
            Declaration::MemoryRegion(mr) => {
                lower_memory_region(config, &mut system_description, mr);
            }
            Declaration::ProtectionDomain(pd) => {
                lower_protection_domain(&mut system_description, &mut channel_id_allocator, pd);
            }
            Declaration::Channel(ch) => {
                lower_channel(&mut system_description, &mut channel_id_allocator, ch);
            }
            Declaration::System(_) => {
                // System declaration is informational; PDs are already added
            }
        }
    }

    for program in &fiducia.programs {
        for mem_mapping in &program.program.mappings {
            lower_memory_map(&mut system_description, program, mem_mapping);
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

fn lower_protection_domain(
    sdf: &mut SystemDescription,
    allocator: &mut ChannelIdAllocator,
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    let mut irqs = Vec::new();
    if let Some(irq) = decl.irq {
        let id = allocator.allocate_for_pd(&decl.name);
        if let Some(id) = id {
            irqs.push(SysIrq {
                id: u64::from(id),
                kind: microkit_tool::sdf::SysIrqKind::Conventional {
                    irq: u64::from(irq),
                    trigger: ArmRiscvIrqTrigger::Level,
                },
            });
        }
    }

    let pd = ProtectionDomain::new(
        None,
        decl.name.clone(),
        decl.priority,
        u64::from(decl.budget),
        u64::from(decl.period),
        false,
        PD_DEFAULT_STACK_SIZE,
        false,
        CpuCore(0),
        program_image,
        Vec::new(),
        irqs,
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
    if let Some(id_a) = allocator.allocate_for_pd(&decl.pd_a) {
        if let Some(id_b) = allocator.allocate_for_pd(&decl.pd_b) {
            let is_sync = matches!(decl.kind, ChannelKind::SyncUni);
            let pd_a_id = sdf
                .protection_domains
                .iter()
                .position(|protection_domain: &ProtectionDomain| {
                    protection_domain.name == decl.pd_a
                })
                .unwrap();
            let pd_b_id = sdf
                .protection_domains
                .iter()
                .position(|protection_domain: &ProtectionDomain| {
                    protection_domain.name == decl.pd_b
                })
                .unwrap();
            let channel = Channel {
                end_a: ChannelEnd {
                    pd: pd_a_id,
                    id: u64::from(id_a),
                    pp: is_sync,
                    notify: true,
                    setvar_id: None,
                },
                end_b: ChannelEnd {
                    pd: pd_b_id,
                    id: u64::from(id_b),
                    pp: is_sync,
                    notify: true,
                    setvar_id: None,
                },
            };

            sdf.channels.push(channel);
        }
    }
}

fn lower_memory_map(
    system_description: &mut SystemDescription,
    program: &PdProgram,
    decl: &MappingDecl,
) {
    if let Some(vaddr) = decl.vaddr {
        let index = system_description
            .protection_domains
            .iter()
            .position(|pd| pd.name == program.pd_name)
            .unwrap();
        system_description
            .protection_domains
            .get_mut(index)
            .unwrap()
            .maps
            .push(SysMap {
                mr: decl.mem_region.clone(),
                vaddr: vaddr.value(),
                perms: decl.perms.as_int(),
                cached: decl.cached,
                text_pos: None,
            });
    }
}

/// Lower a parsed [`Fiducia`] to the internal [`SDF`] IR.
///
/// This path is used for `--emit=ir` (XML debug output).  It does not require
/// `MICROKIT_SDK` and is Config-free — suitable for offline tooling and IR
/// inspection.  The resulting [`SDF`] can be serialised to SDF XML via
/// [`crate::xml::write_system_xml`].
pub fn lower_ir(fiducia: &Fiducia) -> SDF {
    let mut sdf = SDF::new();
    let mut channel_id_allocator = ChannelIdAllocator::new();

    for decl in &fiducia.system.declarations {
        match decl {
            Declaration::MemoryRegion(mr) => {
                let page_count = mr.size.value() / mr.page_size.value();
                let phys_addr = mr.phys_addr.map(|a| a.value());
                sdf.memory_regions.push(SdfMemoryRegion::new(
                    mr.name.clone(),
                    page_count,
                    mr.page_size,
                    phys_addr,
                ));
            }
            Declaration::ProtectionDomain(pd) => {
                let mut sdf_pd = SdfPD::new(
                    pd.name.clone(),
                    u32::from(pd.priority),
                    format!("{}.elf", pd.name),
                    pd.budget,
                    pd.period,
                );
                if let Some(irq) = pd.irq {
                    let id = channel_id_allocator.allocate_for_pd(&pd.name);
                    if let Some(id) = id {
                        sdf_pd.irqs.push(SdfIrq {
                            irq: u32::from(irq),
                            id,
                            trigger: IrqTrigger::Level,
                        });
                    }
                }
                sdf.protection_domains.push(sdf_pd);
            }
            Declaration::Channel(ch) => {
                if let Some(id_a) = channel_id_allocator.allocate_for_pd(&ch.pd_a) {
                    if let Some(id_b) = channel_id_allocator.allocate_for_pd(&ch.pd_b) {
                        let is_sync = matches!(ch.kind, ChannelKind::SyncUni);
                        sdf.channels.push(SdfChannel {
                            end_a: SdfChannelEnd {
                                pd: ch.pd_a.clone(),
                                id: id_a,
                                pp: is_sync,
                            },
                            end_b: SdfChannelEnd {
                                pd: ch.pd_b.clone(),
                                id: id_b,
                                pp: is_sync,
                            },
                        });
                    }
                }
            }
            Declaration::System(_) => {}
        }
    }

    for program in &fiducia.programs {
        let pd = sdf
            .protection_domains
            .iter_mut()
            .find(|p| p.name == program.pd_name);
        if let Some(pd) = pd {
            for mapping in &program.program.mappings {
                if let Some(vaddr) = mapping.vaddr {
                    pd.maps.push(SdfMapping {
                        mr: mapping.mem_region.clone(),
                        vaddr: vaddr.value(),
                        perms: mapping.perms,
                        cached: mapping.cached,
                    });
                }
            }
        }
    }

    sdf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::init_config,
        parser::{parse_program, parse_system},
        validate::validate,
    };

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_memory_region() {
        // Format: secLabel? MemoryRegion name(size (,pagesize)? (, physAddr)?);
        // Size 0xa000 with default page_size (0x1000) = 10 pages
        let input = "Low MemoryRegion mr1(0x1000);";
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let fiducia = Fiducia {
            system: program,
            programs: Vec::new(),
        };
        let system = lower(&config, &fiducia);

        assert_eq!(system.memory_regions.len(), 1);
        assert_eq!(system.memory_regions[0].name, "mr1");
        assert_eq!(system.memory_regions[0].page_count, 1);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_protection_domain() {
        // Format: ProtectionDomain name(priority, irq, budget, period);
        let input = "ProtectionDomain pd1(100, 32, 1000, 100000);";
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let fiducia = Fiducia {
            system: program,
            programs: Vec::new(),
        };
        let system = lower(&config, &fiducia);

        assert_eq!(system.protection_domains.len(), 1);
        assert_eq!(system.protection_domains[0].name, "pd1");
        assert_eq!(system.protection_domains[0].priority, 100);
        assert_eq!(system.protection_domains[0].budget, 1000);
        assert_eq!(system.protection_domains[0].period, 100000);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_channel() {
        let input = r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Chan ch1 = pd1 <-> pd2;
"#;
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let fiducia = Fiducia {
            system: program,
            programs: Vec::new(),
        };
        let system = lower(&config, &fiducia);

        assert_eq!(system.protection_domains.len(), 2);
        assert_eq!(system.channels.len(), 1);
        assert_eq!(system.channels[0].end_a.pd, 0);
        assert_eq!(system.channels[0].end_b.pd, 1);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_sync_channel() {
        let input = r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Sync Chan ch1 = pd1 --> pd2;
"#;
        let program = parse_system(input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let fiducia = Fiducia {
            system: program,
            programs: Vec::new(),
        };
        let system = lower(&config, &fiducia);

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

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_memory_mapping() {
        let input = r#"
ProtectionDomain pd1(100, 32, 1000, 100000);
Low MemoryRegion mr1(0x1000);
"#;
        let pd_input = r#"Low Mapping buffer(mr1, "rw", false);"#;
        let program = parse_system(input).unwrap();
        let pd_program = parse_program(pd_input).unwrap();
        let config = init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap();
        let mut programs = Vec::new();
        programs.push(PdProgram {
            pd_name: "pd1".to_string(),
            program: pd_program,
        });
        let _ = validate(&program, &mut programs);
        let fiducia = Fiducia {
            system: program,
            programs,
        };
        let system = lower(&config, &fiducia);

        assert_eq!(system.protection_domains.len(), 1);
        assert_eq!(system.protection_domains[0].maps.len(), 1);
        assert_eq!(system.protection_domains[0].maps[0].mr, "mr1".to_string());
        assert_eq!(system.protection_domains[0].maps[0].cached, false);
        assert_eq!(system.protection_domains[0].maps[0].perms, 0b11);
    }
}
