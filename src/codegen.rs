//! Code generation — lowers a parsed AST to a `microkit_tool::SystemDescription`
//! for Microkit image generation (fic's default emit mode).
//!
//! # Example
//!
//! ```
//! let mut system = fic::parser::parse_system(r#"
//!     MemoryRegion buf(0x1000);
//!     ProtectionDomain pd1(100);
//!     ProtectionDomain pd2(200);
//!     Chan ch = pd1 <-> pd2;
//!     System = pd1 ||| pd2;
//! "#).unwrap();
//! // Channel/IRQ ids are assigned by the allocate pass on the clean AST.
//! fic::pass::allocate::allocate_channel_ids(&mut system);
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
//! let sdf = fic::codegen::lower(&config, &fiducia);
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::path::{Path, PathBuf};

use crate::parser::allocator::ChannelIds;
use crate::parser::{
    ChannelDecl, ChannelKind, Fiducia, MappingDecl, MemoryRegionDecl, PdProgram,
    ProtectionDomainDecl,
};
use microkit_tool::elf::ElfFile;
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
    // Channel/IRQ ids are allocated once at parse time and stored on the
    // AST (`System::channel_ids`); read them here rather than re-deriving.
    let ids = &fiducia.system.channel_ids;

    for mr in &fiducia.system.memory_regions {
        lower_memory_region(&mut system_description, mr);
    }
    for pd in &fiducia.system.protection_domains {
        lower_protection_domain(config, &mut system_description, ids, pd);
    }
    for ch in &fiducia.system.channels {
        lower_channel(&mut system_description, ids, ch);
    }

    for program in &fiducia.programs {
        for mem_mapping in &program.program.mappings {
            lower_memory_map(config, &mut system_description, program, mem_mapping);
            lower_mapping_setvars(&mut system_description, program, mem_mapping);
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
    ids: &ChannelIds,
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    let setvars = Vec::new();

    // No `irq_ch` setvar: the id is deterministic and known at compile time,
    // so it is baked into the generated C as a compile-time constant
    // (`emit::c::loader_symbols`, from this same `ids` table) rather than
    // patched into the ELF. The old `irq_ch` setvar named a fic-specific
    // symbol that need not exist in the PD's ELF (e.g. prebuilt sDDF driver
    // ELFs), which made image generation fail with "symbol not found".
    let mut irqs = Vec::new();
    if let Some(irq) = decl.irq {
        if let Some(id) = ids.irq_id(&decl.name) {
            irqs.push(SysIrq {
                id: u64::from(id),
                kind: microkit_tool::sdf::SysIrqKind::Conventional {
                    irq: u64::from(irq),
                    trigger: ArmRiscvIrqTrigger::Level,
                },
            });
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

fn lower_channel(sdf: &mut SystemDescription, ids: &ChannelIds, decl: &ChannelDecl) {
    if let Some(id_a) = ids.channel_id(&decl.sender, &decl.name) {
        if let Some(id_b) = ids.channel_id(&decl.receiver, &decl.name) {
            let is_sync = matches!(decl.kind, ChannelKind::SyncUni);
            let pd_a_id = sdf
                .protection_domains
                .iter()
                .position(|protection_domain: &ProtectionDomain| {
                    protection_domain.name == decl.sender
                })
                .unwrap();
            let pd_b_id = sdf
                .protection_domains
                .iter()
                .position(|protection_domain: &ProtectionDomain| {
                    protection_domain.name == decl.receiver
                })
                .unwrap();
            // The channel id is baked into the generated C as a compile-time
            // constant (`emit::c::loader_symbols`, using this same `ids`
            // table), not patched into the ELF at build time — Microkit SDK
            // >=2.x auto-patches the `microkit_notifications` bitmask itself
            // and has no per-channel-name symbol to patch.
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

/// Auto-emit `setvar` candidates for one mapping, by naming convention.
///
/// For a mapping named `m`, the Microkit loader can patch the ELF symbols
/// `m_vaddr`, `m_paddr`, and `m_size` with the mapping's virtual address and
/// its region's physical address and size. These are *candidates*: before
/// image generation, `prune_missing_setvars` drops any whose symbol is not
/// present in the PD's compiled ELF (the loader hard-errors on a missing
/// symbol, and most C files only declare the symbols they use).
fn lower_mapping_setvars(
    system_description: &mut SystemDescription,
    program: &PdProgram,
    decl: &MappingDecl,
) {
    let Some(vaddr) = decl.vaddr else { return };
    let Some(pd) = system_description
        .protection_domains
        .iter_mut()
        .find(|pd| pd.name == program.pd_name)
    else {
        return;
    };
    pd.setvars.extend([
        SysSetVar {
            symbol: format!("{}_vaddr", decl.name),
            kind: SysSetVarKind::Vaddr {
                address: vaddr.value(),
            },
        },
        SysSetVar {
            symbol: format!("{}_paddr", decl.name),
            kind: SysSetVarKind::Paddr {
                region: decl.mem_region.clone(),
            },
        },
        SysSetVar {
            symbol: format!("{}_size", decl.name),
            kind: SysSetVarKind::Size {
                mr: decl.mem_region.clone(),
            },
        },
    ]);
}

/// Drop mapping-derived setvar candidates whose symbol does not exist in the
/// PD's compiled ELF, located via `search_paths`.
///
/// Channel and IRQ ids are no longer setvar candidates (baked into the
/// generated C as compile-time constants instead — see
/// `emit::c::loader_symbols`), so every remaining setvar here is a mapping
/// vaddr/paddr/size candidate.
pub fn prune_missing_setvars(
    system_description: &mut SystemDescription,
    search_paths: &[PathBuf],
) -> Result<(), String> {
    for pd in &mut system_description.protection_domains {
        let elf_path = search_paths
            .iter()
            .map(|p| p.join(&pd.program_image))
            .find(|p| p.exists())
            .ok_or_else(|| {
                format!(
                    "program image '{}' for PD '{}' not found in search paths",
                    pd.program_image.display(),
                    pd.name
                )
            })?;
        let elf = ElfFile::from_path(&elf_path)?;
        pd.setvars.retain(|sv| elf.find_symbol(&sv.symbol).is_ok());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::exit;

    use super::*;
    use crate::parser::ast::Fiducia;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::allocate::allocate_channel_ids;
    use crate::pass::validate::validate;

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
    fn test_lower_irq_pd_has_no_irq_ch_setvar() {
        // No `irq_ch` setvar (#106 bug 2): the `irq_ch` symbol was a
        // fic-specific convention absent from real PD ELFs, so the id is
        // baked into the generated C as a compile-time constant instead
        // (`emit::c::loader_symbols`).
        let config = config();
        let mut system = parse_system("ProtectionDomain pd1(100, 32);").unwrap();
        allocate_channel_ids(&mut system);
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains[0].irqs.len(), 1);
        assert!(sdf.protection_domains[0].setvars.is_empty());
    }

    #[test]
    fn test_lower_channel() {
        let config = config();
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nChan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system);
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains.len(), 2);
        assert_eq!(sdf.channels.len(), 1);
        assert_eq!(sdf.channels[0].end_a.pd, 0);
        assert_eq!(sdf.channels[0].end_b.pd, 1);

        // No per-channel-name setvar (#106 bug 3) — the id is baked into the
        // generated C as a compile-time constant instead.
        assert!(sdf.channels[0].end_a.setvar_id.is_none());
        assert!(sdf.channels[0].end_b.setvar_id.is_none());
        assert!(sdf.protection_domains[0].setvars.is_empty());
        assert!(sdf.protection_domains[1].setvars.is_empty());
    }

    #[test]
    fn test_lower_sync_channel() {
        let config = config();
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nSync Chan ch1 = pd1 --> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system);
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

    #[test]
    fn test_lower_mapping_setvar_candidates() {
        let config = config();
        let system =
            parse_system("ProtectionDomain pd1(100);\nLow MemoryRegion mr1(0x1000);").unwrap();
        let pd_program = parse_program(r#"Low Mapping buffer(mr1, 0x2_000_000, "rw");"#).unwrap();
        let mut programs = vec![crate::parser::ast::PdProgram {
            pd_name: "pd1".to_string(),
            program: pd_program,
        }];
        let _ = validate(&system, &mut programs);
        let fiducia = Fiducia { system, programs };
        let sdf = lower(&config, &fiducia);

        let setvars = &sdf.protection_domains[0].setvars;
        assert_eq!(setvars.len(), 3);
        assert_eq!(setvars[0].symbol, "buffer_vaddr");
        assert!(
            matches!(setvars[0].kind, SysSetVarKind::Vaddr { address } if address == 0x2_000_000)
        );
        assert_eq!(setvars[1].symbol, "buffer_paddr");
        assert!(matches!(setvars[1].kind, SysSetVarKind::Paddr { ref region } if region == "mr1"));
        assert_eq!(setvars[2].symbol, "buffer_size");
        assert!(matches!(setvars[2].kind, SysSetVarKind::Size { ref mr } if mr == "mr1"));
    }
}
