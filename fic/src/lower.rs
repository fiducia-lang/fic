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
//!
//! let sdk_env = std::env::var("MICROKIT_SDK");
//! let sdk_dir = match sdk_env {
//!     Ok(ref value) => std::path::Path::new(value),
//!     Err(err) => {
//!         println!("Could not read MICROKIT_SDK environment variable: {err}");
//!         std::path::Path::new("/")
//!     }
//! };
//! let config = microkit_tool::sel4::Config::from_board_profile(
//!     &"qemu_virt_aarch64".to_string(),
//!     &"debug".to_string(),
//!     &sdk_dir,
//! ).unwrap();
//! let sdf = fic::lower::lower(&config, &fiducia);
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::path::Path;

use crate::parser::allocator::ChannelIdAllocator;
use crate::parser::ast::{AssignRhs, ConstructorAssign, VarField};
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
    SysMemoryRegionPaddr, SysSetVar, SysSetVarKind, SystemDescription, PD_DEFAULT_STACK_SIZE,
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
                lower_memory_region(&mut system_description, mr);
            }
            Declaration::ProtectionDomain(pd) => {
                lower_protection_domain(
                    config,
                    &mut system_description,
                    &mut channel_id_allocator,
                    pd,
                );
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
            lower_memory_map(config, &mut system_description, program, mem_mapping);
        }
        for assignment in &program.program.constructor {
            lower_assignment(&mut system_description, program, assignment);
        }
    }

    system_description
}

fn lower_memory_region(system_description: &mut SystemDescription, decl: &MemoryRegionDecl) {
    let phys_addr = match decl.phys_addr {
        Some(a) => SysMemoryRegionPaddr::Specified(a.value()),
        None => SysMemoryRegionPaddr::Unspecified,
    };
    if let Ok(mr) = SysMemoryRegion::new(
        decl.name.clone(),
        decl.size.value(),
        (decl.page_size as u64).into(),
        true,
        phys_addr,
        microkit_tool::sdf::SysMemoryRegionKind::User,
    ) {
        system_description.memory_regions.push(mr);
    }
}

fn lower_protection_domain(
    config: &Config,
    sdf: &mut SystemDescription,
    allocator: &mut ChannelIdAllocator,
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    let mut setvars = Vec::new();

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
            setvars.push(SysSetVar {
                symbol: "irq_ch".to_string(),
                kind: SysSetVarKind::Id { id: u64::from(id) },
            })
        }
    }

    if let Ok(pd) = ProtectionDomain::new(
        config,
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
        setvars,
        None,
        Vec::new(),
        false,
        None,
    ) {
        sdf.protection_domains.push(pd);
    }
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
                    setvar_id: Some(decl.name.clone()),
                },
                end_b: ChannelEnd {
                    pd: pd_b_id,
                    id: u64::from(id_b),
                    pp: is_sync,
                    notify: true,
                    setvar_id: Some(decl.name.clone()),
                },
            };

            sdf.protection_domains
                .get_mut(pd_a_id)
                .unwrap()
                .setvars
                .push(SysSetVar {
                    symbol: decl.name.clone(),
                    kind: SysSetVarKind::Id {
                        id: u64::from(id_a),
                    },
                });

            sdf.protection_domains
                .get_mut(pd_b_id)
                .unwrap()
                .setvars
                .push(SysSetVar {
                    symbol: decl.name.clone(),
                    kind: SysSetVarKind::Id {
                        id: u64::from(id_b),
                    },
                });

            sdf.channels.push(channel);
        }
    }
}

fn lower_memory_map(
    config: &Config,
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
        if let Ok(sys_map) = SysMap::new(
            decl.mem_region.clone(),
            vaddr.value(),
            decl.perms.as_int(),
            decl.cached,
            config.pd_map_max_vaddr(PD_DEFAULT_STACK_SIZE),
        ) {
            system_description
                .protection_domains
                .get_mut(index)
                .unwrap()
                .maps
                .push(sys_map);
        }
    }
}

fn lower_assignment(
    system_description: &mut SystemDescription,
    program: &PdProgram,
    decl: &ConstructorAssign,
) {
    if let AssignRhs::MappingField {
        mapping: map,
        field,
    } = &decl.rhs
    {
        let setvar_kind = match field {
            VarField::Vaddr => {
                let address = &program
                    .program
                    .mappings
                    .iter()
                    .find(|mapping| mapping.name == map.clone())
                    .unwrap()
                    .vaddr;
                SysSetVarKind::Vaddr {
                    address: address.unwrap().value(),
                }
            }
            VarField::Paddr => {
                let name = &program
                    .program
                    .mappings
                    .iter()
                    .find(|mapping| mapping.name == map.clone())
                    .unwrap()
                    .mem_region;
                SysSetVarKind::Paddr {
                    region: name.clone(),
                }
            }
            VarField::Size => {
                let name = &program
                    .program
                    .mappings
                    .iter()
                    .find(|mapping| mapping.name == map.clone())
                    .unwrap()
                    .mem_region;
                SysSetVarKind::Size { mr: name.clone() }
            }
        };
        let set_var = SysSetVar {
            symbol: decl.var.clone(),
            kind: setvar_kind,
        };

        let index = system_description
            .protection_domains
            .iter()
            .position(|pd| pd.name == program.pd_name)
            .unwrap();
        system_description
            .protection_domains
            .get_mut(index)
            .unwrap()
            .setvars
            .push(set_var);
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
    use std::process::exit;

    use super::*;
    use crate::parser::ast::Fiducia;
    use crate::parser::{parse_program, parse_system};
    use crate::validate::validate;

    fn config() -> Config {
        let sdk_env = std::env::var("MICROKIT_SDK");

        let sdk_dir = match sdk_env {
            Ok(ref value) => Path::new(value),
            Err(err) => {
                println!("Could not read MICROKIT_SDK environment variable: {err}");
                exit(1);
            }
        };

        if !sdk_dir.exists() {
            eprintln!(
                "Error: SDK directory '{}' does not exist.",
                sdk_dir.display()
            );
            std::process::exit(1);
        }
        Config::from_board_profile(
            &"qemu_virt_aarch64".to_string(),
            &"debug".to_string(),
            &sdk_dir,
        )
        .unwrap()
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_memory_region() {
        let config = config();
        let system = parse_system("Low MemoryRegion mr1(0x1000);").unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.memory_regions.len(), 1);
        assert_eq!(sdf.memory_regions[0].name, "mr1");
        assert_eq!(sdf.memory_regions[0].page_count, 1);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_protection_domain() {
        let config = config();
        let system = parse_system("ProtectionDomain pd1(100, 32, 1000, 100000);").unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains.len(), 1);
        assert_eq!(sdf.protection_domains[0].name, "pd1");
        assert_eq!(sdf.protection_domains[0].priority, 100);
        assert_eq!(sdf.protection_domains[0].budget, 1000);
        assert_eq!(sdf.protection_domains[0].period, 100000);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_channel() {
        let config = config();
        let system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nChan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains.len(), 2);
        assert_eq!(sdf.channels.len(), 1);
        assert_eq!(sdf.channels[0].end_a.pd, 0);
        assert_eq!(sdf.channels[0].end_b.pd, 1);
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_sync_channel() {
        let config = config();
        let system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nSync Chan ch1 = pd1 --> pd2;",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.channels.len(), 1);
        assert!(sdf.channels[0].end_a.pp, "Sync channel should have pp=true");
        assert!(sdf.channels[0].end_b.pp, "Sync channel should have pp=true");
    }

    #[test]
    #[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
    fn test_lower_memory_mapping() {
        let config = config();
        let system = parse_system(
            "ProtectionDomain pd1(100, 32, 1000, 100000);\nLow MemoryRegion mr1(0x1000);",
        )
        .unwrap();
        let pd_program = parse_program(r#"Low Mapping buffer(mr1, "rw", false);"#).unwrap();
        let mut programs = vec![crate::parser::ast::PdProgram {
            pd_name: "pd1".to_string(),
            program: pd_program,
        }];
        let _ = validate(&system, &mut programs);
        let fiducia = Fiducia { system, programs };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains[0].maps.len(), 1);
        assert_eq!(sdf.protection_domains[0].maps[0].mr, "mr1");
        assert!(!sdf.protection_domains[0].maps[0].cached);
        assert_eq!(sdf.protection_domains[0].maps[0].perms, 0b11);
    }
}
