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
//! fic::pass::allocate::allocate_channel_ids(&mut system).unwrap();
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
/// - `Channel` -> reads the allocated per-PD ids from the endpoints, sets `pp`
///   for sync channels, and emits an `Id` setvar per PD to loader-patch them
/// - `System` -> ignored (informational; PDs are already added individually)
pub fn lower(config: &Config, fiducia: &Fiducia) -> SystemDescription {
    let mut system_description: SystemDescription = SystemDescription {
        protection_domains: Vec::new(),
        memory_regions: Vec::new(),
        channels: Vec::new(),
    };
    // Channel/IRQ ids live on the AST endpoints (filled by `pass::allocate`);
    // read them off each decl rather than re-deriving.
    for mr in &fiducia.system.memory_regions {
        lower_memory_region(&mut system_description, mr);
    }
    for pd in &fiducia.system.protection_domains {
        lower_protection_domain(config, &mut system_description, pd);
    }
    for ch in &fiducia.system.channels {
        lower_channel(&mut system_description, ch);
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
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    // Channel-id setvars are added by `lower_channel`; the IRQ one (if any) is
    // added below. Each patches a loader-patched `uint64_t` global the generated
    // C declares (see `emit::c::loader_symbols`); `prune_missing_setvars` drops
    // any whose symbol is absent from the PD's ELF (e.g. prebuilt sDDF ELFs).
    let mut setvars = Vec::new();

    let mut irqs = Vec::new();
    if let Some(irq) = decl.irq {
        // The IRQ's channel id is `pd.irq` itself. The generated C reads it
        // from a loader-patched `uint64_t irq_ch;` global, so patch that symbol.
        irqs.push(SysIrq {
            id: u64::from(irq),
            kind: microkit_tool::sdf::SysIrqKind::Conventional {
                irq: u64::from(irq),
                trigger: ArmRiscvIrqTrigger::Level,
            },
        });
        setvars.push(SysSetVar {
            symbol: "irq_ch".to_string(),
            kind: SysSetVarKind::Id { id: u64::from(irq) },
        });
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

fn lower_channel(sdf: &mut SystemDescription, decl: &ChannelDecl) {
    let (Some(id_a), Some(id_b)) = (decl.sender.id, decl.receiver.id) else {
        return;
    };
    let is_sync = matches!(decl.kind, ChannelKind::SyncUni);
    let pd_a_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.sender.pd)
        .unwrap();
    let pd_b_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.receiver.pd)
        .unwrap();
    // Each PD reads its own end's id from a loader-patched `uint64_t <chan>;`
    // global the generated C declares (`emit::c::loader_symbols`); patch that
    // symbol with the allocated id. `setvar_id` stays `None` — it is only
    // honoured by the tool's SDF-XML parser, not our in-memory build; the
    // patcher (`symbols.rs`) reads `pd.setvars`. `prune_missing_setvars` drops
    // the setvar for a PD whose ELF lacks the symbol (prebuilt/sDDF ELFs).
    sdf.protection_domains[pd_a_id].setvars.push(SysSetVar {
        symbol: decl.name.clone(),
        kind: SysSetVarKind::Id {
            id: u64::from(id_a),
        },
    });
    sdf.protection_domains[pd_b_id].setvars.push(SysSetVar {
        symbol: decl.name.clone(),
        kind: SysSetVarKind::Id {
            id: u64::from(id_b),
        },
    });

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
/// Drops setvars whose target symbol is absent from the PD's ELF. Every setvar
/// is a candidate: mapping vaddr/paddr/size, channel-id (`<chan>`), and the IRQ
/// (`irq_ch`) — the generated C declares all of these as loader-patched
/// globals, but a PD backed by a prebuilt/imported ELF (e.g. an sDDF driver)
/// may not, so those are pruned rather than erroring at image generation.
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
    fn test_lower_irq_emits_irq_ch_setvar() {
        // A PD with a hardware IRQ gets a `SysIrq` and an `irq_ch` Id setvar,
        // both keyed off `pd.irq` (the id is `pd.irq` itself). The generated C
        // reads a loader-patched `uint64_t irq_ch;` global.
        let config = config();
        let mut system = parse_system("ProtectionDomain pd1(100, 32);").unwrap();
        allocate_channel_ids(&mut system).unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains[0].irqs.len(), 1);
        assert!(sdf.protection_domains[0].setvars.iter().any(|sv| {
            sv.symbol == "irq_ch" && matches!(sv.kind, SysSetVarKind::Id { id: 32 })
        }));
    }

    #[test]
    fn test_lower_channel() {
        let config = config();
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nChan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system).unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let sdf = lower(&config, &fiducia);

        assert_eq!(sdf.protection_domains.len(), 2);
        assert_eq!(sdf.channels.len(), 1);
        assert_eq!(sdf.channels[0].end_a.pd, 0);
        assert_eq!(sdf.channels[0].end_b.pd, 1);

        // Each PD gets an `Id` setvar named for the channel, carrying its own
        // end's id (loader-patches the `uint64_t ch1;` global in that PD's C).
        // `setvar_id` stays None — we use explicit `pd.setvars`.
        assert!(sdf.channels[0].end_a.setvar_id.is_none());
        assert!(sdf.channels[0].end_b.setvar_id.is_none());
        let id_a = sdf.channels[0].end_a.id;
        let id_b = sdf.channels[0].end_b.id;
        assert!(sdf.protection_domains[0]
            .setvars
            .iter()
            .any(|sv| sv.symbol == "ch1"
                && matches!(sv.kind, SysSetVarKind::Id { id } if id == id_a)));
        assert!(sdf.protection_domains[1]
            .setvars
            .iter()
            .any(|sv| sv.symbol == "ch1"
                && matches!(sv.kind, SysSetVarKind::Id { id } if id == id_b)));
    }

    #[test]
    fn test_lower_sync_channel() {
        let config = config();
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nSync Chan ch1 = pd1 --> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system).unwrap();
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
