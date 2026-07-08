//! Code generation — lowers a parsed AST to a `microkit_tool::SystemDescription`
//! for Microkit image generation (fic's default emit mode).
//!
//! Also owns channel/IRQ id allocation (moved from `pass::materialize`,
//! #233): only the SDF/image backends (this module and `emit::sdf`) need
//! ids at all, so allocation happens here rather than as part of universal
//! materialization. `emit::sdf::lower` calls the same
//! [`allocate_channel_and_irq_ids`] helper rather than duplicating it.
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
//! let fiducia = fic::ast::Fiducia {system, programs: Vec::new()};
//! let symtab = fic::pass::resolve::resolve(&fiducia.system, &fiducia.programs).unwrap();
//! let layout = fic::pass::materialize::materialize(&symtab, &fiducia).unwrap();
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
//! let sdf = fic::codegen::lower(&config, &fiducia, &layout).unwrap();
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ast::{
    ChannelDecl, ChannelKind, Fiducia, MappingDecl, MemoryRegionDecl, PdProgram, Permission,
    ProtectionDomainDecl,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::materialize::VaddrLayout;
use microkit_tool::elf::ElfFile;
use microkit_tool::sdf::{
    Channel, ChannelEnd, CpuCore, ProtectionDomain, SysIrq, SysMap, SysMemoryRegion,
    SysMemoryRegionPaddr, SysSetVar, SysSetVarKind, SystemDescription, PD_DEFAULT_STACK_SIZE,
};
use microkit_tool::sel4::{ArmRiscvIrqTrigger, Config};

/// Per-PD channel ID allocator (max 62 channels per PD).
#[derive(Debug)]
struct ChannelIdAllocator {
    pd_channel_ids: HashMap<String, u32>,
}

impl ChannelIdAllocator {
    /// Maximum channel ID (seL4 Microkit limitation).
    const MAX_CHANNEL_ID: u32 = 62;

    /// Create a new channel ID allocator.
    fn new() -> Self {
        Self {
            pd_channel_ids: HashMap::new(),
        }
    }

    /// Allocate the next channel ID for a protection domain.
    ///
    /// Returns `None` if the PD has exceeded [`MAX_CHANNEL_ID`](Self::MAX_CHANNEL_ID).
    fn allocate_for_pd(&mut self, pd_name: &str) -> Option<u32> {
        let next_id: &mut u32 = self.pd_channel_ids.entry(pd_name.to_string()).or_insert(0);

        if *next_id > Self::MAX_CHANNEL_ID {
            return None;
        }

        let channel_id = *next_id;
        *next_id += 1;

        Some(channel_id)
    }
}

impl Default for ChannelIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// `(channel_ids, irq_ids)`: `channel_ids` is parallel to
/// `fiducia.system.channels` (`(sender id, receiver id)` per channel);
/// `irq_ids` maps PD name -> its IRQ slot, for PDs with `irq: Some`.
type ChannelAndIrqIds<'s> = (Vec<(u32, u32)>, HashMap<&'s str, u32>);

/// Allocate per-PD channel/IRQ notification slot ids for `fiducia`.
///
/// IRQ notification slots and channel endpoint ids share one id space per
/// PD (both are just "slot N in this PD's notification table"), so they
/// must be allocated from the same counter, in declaration order, to
/// guarantee they never collide.
pub(crate) fn allocate_channel_and_irq_ids(
    fiducia: &Fiducia,
) -> Result<ChannelAndIrqIds<'_>, Diagnostics> {
    let mut errors = Vec::new();
    let mut id_alloc = ChannelIdAllocator::new();
    let mut irq_ids = HashMap::new();

    for pd in &fiducia.system.protection_domains {
        if pd.irq.is_some() {
            match id_alloc.allocate_for_pd(&pd.name) {
                Some(id) => {
                    irq_ids.insert(pd.name.as_str(), id);
                }
                None => errors.push(Diagnostic::at(
                    format!(
                        "protection domain '{}': too many channels/IRQs (max {})",
                        pd.name,
                        ChannelIdAllocator::MAX_CHANNEL_ID + 1
                    ),
                    pd.span.clone(),
                    fiducia.system.filename.clone(),
                )),
            }
        }
    }

    let mut channel_ids = Vec::with_capacity(fiducia.system.channels.len());
    for ch in &fiducia.system.channels {
        let id_a = id_alloc.allocate_for_pd(&ch.sender);
        let id_b = id_alloc.allocate_for_pd(&ch.receiver);
        match (id_a, id_b) {
            (Some(a), Some(b)) => channel_ids.push((a, b)),
            _ => errors.push(Diagnostic::at(
                format!(
                    "channel '{}': too many channels/IRQs for a protection domain (max {})",
                    ch.name,
                    ChannelIdAllocator::MAX_CHANNEL_ID + 1
                ),
                ch.span.clone(),
                fiducia.system.filename.clone(),
            )),
        }
    }

    Diagnostics::finish(errors, (channel_ids, irq_ids))
}

/// Lower a parsed [`System`] AST to the [`SDF`] IR, using vaddrs already
/// resolved by [`materialize`](crate::pass::materialize::materialize) and
/// channel/IRQ ids allocated here.
///
/// Converts each declaration type:
/// - `MemoryRegion` -> computes `page_count` from `size / page_size`
/// - `ProtectionDomain` -> generates `program_image` as `{name}.elf`
/// - `Channel` -> looks up per-PD channel IDs, sets `pp` for sync channels
/// - `System` -> ignored (informational; PDs are already added individually)
pub fn lower(
    config: &Config,
    fiducia: &Fiducia,
    layout: &VaddrLayout,
) -> Result<SystemDescription, Diagnostics> {
    let (channel_ids, irq_ids) = allocate_channel_and_irq_ids(fiducia)?;

    let mut system_description: SystemDescription = SystemDescription {
        protection_domains: Vec::new(),
        memory_regions: Vec::new(),
        channels: Vec::new(),
    };

    for mr in &fiducia.system.memory_regions {
        lower_memory_region(&mut system_description, mr);
    }
    for pd in &fiducia.system.protection_domains {
        let irq_id = irq_ids.get(pd.name.as_str()).copied();
        lower_protection_domain(config, &mut system_description, irq_id, pd);
    }
    for (ch, &(id_a, id_b)) in fiducia.system.channels.iter().zip(&channel_ids) {
        lower_channel(&mut system_description, ch, id_a, id_b);
    }

    for program in &fiducia.programs {
        for mem_mapping in &program.program.mappings {
            lower_memory_map(
                config,
                &mut system_description,
                program,
                mem_mapping,
                layout,
            );
            lower_mapping_setvars(&mut system_description, program, mem_mapping, layout);
        }
    }

    for ch in &fiducia.system.channels {
        lower_buffer_maps(config, &mut system_description, ch, layout);
    }

    Ok(system_description)
}

fn lower_memory_region(system_description: &mut SystemDescription, decl: &MemoryRegionDecl) {
    let phys_addr = match decl.phys_addr {
        Some(a) => SysMemoryRegionPaddr::Specified(a.value()),
        // ToolAllocated (not Unspecified): the region gets one physically
        // contiguous placement the tool knows about, so `<name>_paddr`
        // setvars patch real addresses — required for DMA rings (virtio).
        // With Unspecified, paddr setvars silently resolve to 0.
        None => SysMemoryRegionPaddr::ToolAllocated(None),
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
    irq_id: Option<u32>,
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    let mut setvars = Vec::new();

    let mut irqs = Vec::new();
    if let (Some(irq), Some(id)) = (decl.irq, irq_id) {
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

fn lower_channel(sdf: &mut SystemDescription, decl: &ChannelDecl, id_a: u32, id_b: u32) {
    let is_sync = matches!(decl.kind, ChannelKind::SyncUni);
    let pd_a_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.sender)
        .unwrap();
    let pd_b_id = sdf
        .protection_domains
        .iter()
        .position(|protection_domain: &ProtectionDomain| protection_domain.name == decl.receiver)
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

fn lower_memory_map(
    config: &Config,
    system_description: &mut SystemDescription,
    program: &PdProgram,
    decl: &MappingDecl,
    layout: &VaddrLayout,
) {
    let Some(&addr) = layout
        .mapping_vaddrs
        .get(&(program.pd_name.as_str(), decl.name.as_str()))
    else {
        return;
    };
    let index = system_description
        .protection_domains
        .iter()
        .position(|pd| pd.name == program.pd_name)
        .unwrap();
    if let Ok(sys_map) = SysMap::new(
        decl.mem_region.clone(),
        addr,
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
    layout: &VaddrLayout,
) {
    let Some(&addr) = layout
        .mapping_vaddrs
        .get(&(program.pd_name.as_str(), decl.name.as_str()))
    else {
        return;
    };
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
            kind: SysSetVarKind::Vaddr { address: addr },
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

/// Map a channel's buffer region into both endpoint PDs (#239), at the
/// vaddrs `materialize` allocated, with the region-name setvar candidates
/// (`<region>_vaddr`/`_paddr`/`_size` — pruned like mapping setvars when
/// the ELF doesn't reference them). Both ends get `rw`: the receive path
/// also writes (slot flags are cleared on `read_next`).
fn lower_buffer_maps(
    config: &Config,
    system_description: &mut SystemDescription,
    ch: &ChannelDecl,
    layout: &VaddrLayout,
) {
    let Some(buffer) = &ch.buffer else { return };
    let region = buffer.region.as_str();
    for pd_name in [ch.sender.as_str(), ch.receiver.as_str()] {
        let Some(&addr) = layout.buffer_vaddrs.get(&(pd_name, region)) else {
            continue; // self-loop second endpoint, or unresolved region
        };
        let Some(pd) = system_description
            .protection_domains
            .iter_mut()
            .find(|pd| pd.name == pd_name)
        else {
            continue;
        };
        // A self-loop channel visits the PD twice; map once.
        if pd.maps.iter().any(|m| m.mr == region) {
            continue;
        }
        if let Ok(sys_map) = SysMap::new(
            buffer.region.clone(),
            addr,
            Permission::RW.as_int(),
            true,
            config.pd_map_max_vaddr(PD_DEFAULT_STACK_SIZE),
        ) {
            pd.maps.push(sys_map);
        }
        pd.setvars.extend([
            SysSetVar {
                symbol: format!("{region}_vaddr"),
                kind: SysSetVarKind::Vaddr { address: addr },
            },
            SysSetVar {
                symbol: format!("{region}_paddr"),
                kind: SysSetVarKind::Paddr {
                    region: buffer.region.clone(),
                },
            },
            SysSetVar {
                symbol: format!("{region}_size"),
                kind: SysSetVarKind::Size {
                    mr: buffer.region.clone(),
                },
            },
        ]);
    }
}

/// Drop mapping-derived setvar candidates whose symbol does not exist in the
/// PD's compiled ELF, located via `search_paths`.
///
/// Channel-ID setvars (`SysSetVarKind::Id`) are kept unconditionally — they
/// are required by the generated event-dispatch code, so a missing symbol
/// there should still fail loudly in `microkit_tool::build`.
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
        pd.setvars.retain(|sv| {
            matches!(sv.kind, SysSetVarKind::Id { .. }) || elf.find_symbol(&sv.symbol).is_ok()
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::exit;

    use super::*;
    use crate::ast::Fiducia;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::materialize::materialize;
    use crate::pass::resolve::resolve;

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
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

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
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        assert_eq!(sdf.protection_domains.len(), 1);
        assert_eq!(sdf.protection_domains[0].name, "pd1");
        assert_eq!(sdf.protection_domains[0].priority, 100);
        assert_eq!(sdf.protection_domains[0].budget, 1000);
        assert_eq!(sdf.protection_domains[0].period, 100000);
    }

    #[test]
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
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        assert_eq!(sdf.protection_domains.len(), 2);
        assert_eq!(sdf.channels.len(), 1);
        assert_eq!(sdf.channels[0].end_a.pd, 0);
        assert_eq!(sdf.channels[0].end_b.pd, 1);
    }

    #[test]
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
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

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
        let programs = vec![crate::ast::PdProgram {
            pd_name: "pd1".to_string(),
            program: pd_program,
        }];
        let fiducia = Fiducia { system, programs };
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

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
        let programs = vec![crate::ast::PdProgram {
            pd_name: "pd1".to_string(),
            program: pd_program,
        }];
        let fiducia = Fiducia { system, programs };
        let symtab = resolve(&fiducia.system, &fiducia.programs).unwrap();
        let layout = materialize(&symtab, &fiducia).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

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

    #[test]
    fn buffer_region_mapped_into_both_endpoints_with_setvars() {
        let config = config();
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
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        for pd in &sdf.protection_domains {
            let map = pd
                .maps
                .iter()
                .find(|m| m.mr == "ring")
                .unwrap_or_else(|| panic!("{}: buffer region not mapped", pd.name));
            assert_eq!(
                map.vaddr,
                *layout
                    .buffer_vaddrs
                    .get(&(pd.name.as_str(), "ring"))
                    .unwrap()
            );
            let symbols: Vec<&str> = pd.setvars.iter().map(|s| s.symbol.as_str()).collect();
            assert!(symbols.contains(&"ring_vaddr"), "{}: {symbols:?}", pd.name);
            assert!(symbols.contains(&"ring_paddr"));
            assert!(symbols.contains(&"ring_size"));
        }
    }

    // --- Channel/IRQ id allocation (moved from pass::materialize — #233) ---

    #[test]
    fn test_channel_id_allocator() {
        let mut allocator = ChannelIdAllocator::new();

        // Allocate for PD "pd1"
        assert_eq!(allocator.allocate_for_pd("pd1"), Some(0));
        assert_eq!(allocator.allocate_for_pd("pd1"), Some(1));
        assert_eq!(allocator.allocate_for_pd("pd1"), Some(2));

        // Allocate for different PD
        assert_eq!(allocator.allocate_for_pd("pd2"), Some(0));
    }

    #[test]
    fn test_channel_id_allocator_max() {
        let mut allocator = ChannelIdAllocator::new();

        // Allocate maximum channels
        for i in 0..=ChannelIdAllocator::MAX_CHANNEL_ID {
            assert_eq!(allocator.allocate_for_pd("pd1"), Some(i));
        }

        // Next allocation should fail
        assert_eq!(allocator.allocate_for_pd("pd1"), None);
    }

    #[test]
    fn allocates_channel_ids_independently_per_pd() {
        let system = parse_system(
            "ProtectionDomain a(10); ProtectionDomain b(20); ProtectionDomain c(30);
             Chan ab = a <-> b; Chan ac = a <-> c;",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let (channel_ids, _) = allocate_channel_and_irq_ids(&fiducia).unwrap();

        assert_eq!(channel_ids, vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn irq_and_channel_ids_share_one_id_space_per_pd() {
        let system = parse_system(
            "ProtectionDomain a(10, 0); ProtectionDomain b(20);
             Chan ab = a <-> b;",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        let (channel_ids, irq_ids) = allocate_channel_and_irq_ids(&fiducia).unwrap();

        assert_eq!(irq_ids.get("a"), Some(&0));
        assert_eq!(channel_ids, vec![(1, 0)]);
    }

    #[test]
    fn too_many_channels_on_one_pd_is_an_error() {
        use std::fmt::Write as _;

        let mut src = String::from("ProtectionDomain a(10);\n");
        for i in 0..=63 {
            let _ = writeln!(src, "ProtectionDomain b{i}(20);");
            let _ = writeln!(src, "Chan ch{i} = a <-> b{i};");
        }
        let system = parse_system(&src).unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        assert!(allocate_channel_and_irq_ids(&fiducia).is_err());
    }
}
