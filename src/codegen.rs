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
//! let fiducia = fic::ast::Fiducia { system, programs: Vec::new(), foreign: Vec::new() };
//! let symtab = fic::pass::symtab::build(&fiducia).unwrap();
//! fic::pass::resolve::resolve(&symtab).unwrap();
//! let layout = fic::pass::materialize::materialize(&symtab).unwrap();
//!
//! let args = microkit_tool::argparse::Args {
//!   sdf_path: std::path::Path::new("").to_path_buf(),
//!   board: "qemu_virt_aarch64".to_string(),
//!   config: "debug".to_string(),
//!   report_path: std::path::Path::new("report.txt").to_path_buf(),
//!   capdl_json_path: None,
//!   viper_output_dir: None,
//!   output_path: std::path::Path::new("test.img").to_path_buf(),
//!   search_paths: vec![],
//!   requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
//!   override_kernel: None,
//! };
//!let sdk = microkit_tool::sdk::Sdk::discover().unwrap();
//!let config = microkit_tool::sel4::Config::build_kernel_config(&args, &sdk).unwrap();
//! let sdf = fic::codegen::lower(&config, &fiducia, &layout).unwrap();
//! assert_eq!(sdf.memory_regions.len(), 1);
//! assert_eq!(sdf.protection_domains.len(), 2);
//! assert_eq!(sdf.channels.len(), 1);
//! ```

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use crate::ast::{
    ChannelDecl, ChannelKind, Fiducia, MappingDecl, MemoryRegionDecl, PdProgram, Permission,
    ProtectionDomainDecl,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::materialize::VaddrLayout;
use microkit_tool::sdf::{parse, SdfAttribute, SdfLocation, SdfNode, SystemDescription};
use microkit_tool::sel4::Config;

/// Struct to implement `SdfNode` for Microkit Tool Node Tree API
#[derive(Clone)]
pub struct FiduciaNode {
    pub(crate) tag_name: Arc<str>,
    pub(crate) children: Vec<FiduciaNode>,
    pub(crate) range: Range<SdfLocation>,
    pub(crate) attributes: Vec<SdfAttribute>,
}

impl<'a> SdfNode<'a> for FiduciaNode {
    fn children(&self) -> Box<dyn Iterator<Item = Box<dyn SdfNode<'a> + 'a>> + 'a> {
        Box::new(
            self.children
                .clone()
                .into_iter()
                .map(|c| Box::new(c) as Box<dyn SdfNode>),
        )
    }
    fn range(&self) -> std::ops::Range<microkit_tool::sdf::SdfLocation> {
        self.range.clone()
    }
    fn attributes(&self) -> Vec<microkit_tool::sdf::SdfAttribute> {
        self.attributes.clone()
    }
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name.as_ref() == name)
            .map(|a| a.value.as_ref())
    }
    fn tag_name(&self) -> &str {
        self.tag_name.as_ref()
    }
}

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

    let mut root = FiduciaNode {
        tag_name: Arc::from("root"),
        children: vec![],
        attributes: vec![],
        range: Range {
            start: SdfLocation { row: 0, col: 0 },
            end: SdfLocation { row: 0, col: 0 },
        },
    };

    for mr in &fiducia.system.memory_regions {
        lower_memory_region(&mut root, mr);
    }
    for pd in &fiducia.system.protection_domains {
        let irq_id = irq_ids.get(pd.name.as_str()).copied();
        lower_protection_domain(&mut root, irq_id, pd);
    }
    for (ch, &(id_a, id_b)) in fiducia.system.channels.iter().zip(&channel_ids) {
        lower_channel(&mut root, ch, id_a, id_b);
    }

    for program in &fiducia.programs {
        for mem_mapping in &program.program.mappings {
            lower_memory_map(&mut root, program, mem_mapping, layout);
        }
    }

    for ch in &fiducia.system.channels {
        lower_buffer_maps(&mut root, ch, layout);
    }

    Ok(parse(Path::new(""), &root, config, &vec![]).unwrap())
}

fn lower_memory_region(root: &mut FiduciaNode, decl: &MemoryRegionDecl) {
    let location = SdfLocation { row: 0, col: 0 };
    let mut node = FiduciaNode {
        tag_name: Arc::from("memory_region"),
        children: vec![],
        attributes: vec![
            SdfAttribute {
                name: Arc::from("name"),
                value: Arc::from(decl.name.as_str()),
                location,
            },
            SdfAttribute {
                name: Arc::from("size"),
                value: Arc::from(decl.size.value().to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("page_size"),
                value: Arc::from(decl.page_size.to_string_number()),
                location,
            },
        ],
        range: Range {
            start: location,
            end: location,
        },
    };
    if let Some(a) = decl.phys_addr {
        node.attributes.push(SdfAttribute {
            name: Arc::from("phys_addr"),
            value: Arc::from(a.to_hex_grouped().as_str()),
            location,
        });
    }
    root.children.push(node);
}

fn lower_protection_domain(
    root: &mut FiduciaNode,
    irq_id: Option<u32>,
    decl: &ProtectionDomainDecl,
) {
    let program_name = format!("{}.elf", decl.name);
    let program_image = Path::new(&program_name).to_path_buf();

    let location = SdfLocation { row: 0, col: 0 };
    let mut node = FiduciaNode {
        tag_name: Arc::from("protection_domain"),
        attributes: vec![
            SdfAttribute {
                name: Arc::from("name"),
                value: Arc::from(decl.name.as_str()),
                location,
            },
            SdfAttribute {
                name: Arc::from("priority"),
                value: Arc::from(decl.priority.to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("budget"),
                value: Arc::from(decl.budget.to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("period"),
                value: Arc::from(decl.period.to_string()),
                location,
            },
        ],
        children: vec![FiduciaNode {
            tag_name: Arc::from("program_image"),
            children: vec![],
            range: Range {
                start: location,
                end: location,
            },
            attributes: vec![SdfAttribute {
                name: Arc::from("path"),
                value: Arc::from(program_image.to_string_lossy()),
                location,
            }],
        }],
        range: Range {
            start: location,
            end: location,
        },
    };

    if let (Some(irq), Some(id)) = (decl.irq, irq_id) {
        node.children.push(FiduciaNode {
            tag_name: Arc::from("irq"),
            children: vec![],
            attributes: vec![
                SdfAttribute {
                    name: Arc::from("irq"),
                    value: Arc::from(irq.to_string()),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("id"),
                    value: Arc::from(id.to_string()),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("setvar_id"),
                    value: Arc::from("irq_ch"),
                    location,
                },
            ],
            range: Range {
                start: location,
                end: location,
            },
        });
    }

    root.children.push(node);
}

fn lower_channel(root: &mut FiduciaNode, decl: &ChannelDecl, id_a: u32, id_b: u32) {
    let is_sync = matches!(decl.kind, ChannelKind::SyncUni);

    let location = SdfLocation { row: 0, col: 0 };

    let node = FiduciaNode {
        tag_name: Arc::from("channel"),
        children: vec![
            FiduciaNode {
                tag_name: Arc::from("end"),
                children: vec![],
                attributes: vec![
                    SdfAttribute {
                        name: Arc::from("pd"),
                        value: Arc::from(decl.sender.as_str()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("id"),
                        value: Arc::from(id_a.to_string()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("pp"),
                        value: Arc::from(is_sync.to_string()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("setvar_id"),
                        value: Arc::from(decl.name.as_str()),
                        location,
                    },
                ],
                range: Range {
                    start: location,
                    end: location,
                },
            },
            FiduciaNode {
                tag_name: Arc::from("end"),
                children: vec![],
                attributes: vec![
                    SdfAttribute {
                        name: Arc::from("pd"),
                        value: Arc::from(decl.receiver.as_str()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("id"),
                        value: Arc::from(id_b.to_string()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("pp"),
                        value: Arc::from("false".to_string()),
                        location,
                    },
                    SdfAttribute {
                        name: Arc::from("setvar_id"),
                        value: Arc::from(decl.name.as_str()),
                        location,
                    },
                ],
                range: Range {
                    start: location,
                    end: location,
                },
            },
        ],
        attributes: vec![],
        range: Range {
            start: location,
            end: location,
        },
    };

    root.children.push(node);
}

fn lower_memory_map(
    root: &mut FiduciaNode,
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

    let location = SdfLocation { row: 0, col: 0 };
    let node = FiduciaNode {
        tag_name: Arc::from("map"),
        children: vec![],
        attributes: vec![
            SdfAttribute {
                name: Arc::from("mr"),
                value: Arc::from(decl.mem_region.as_str()),
                location,
            },
            SdfAttribute {
                name: Arc::from("vaddr"),
                value: Arc::from(addr.to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("perms"),
                value: Arc::from(decl.perms.to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("cached"),
                value: Arc::from(decl.cached.to_string()),
                location,
            },
            SdfAttribute {
                name: Arc::from("setvar_vaddr"),
                value: Arc::from(format!("{}_vaddr", decl.name)),
                location,
            },
            SdfAttribute {
                name: Arc::from("setvar_size"),
                value: Arc::from(format!("{}_size", decl.name)),
                location,
            },
        ],
        range: Range {
            start: location,
            end: location,
        },
    };

    /*let setvar = FiduciaNode {
        tag_name: Arc::from("setvar"),
        children: vec![],
        attributes: vec![
            SdfAttribute {
                name: Arc::from("symbol"),
                value: Arc::from(format!("{}_paddr", decl.name)),
                location,
            },
            SdfAttribute {
                name: Arc::from("region_paddr"),
                value: Arc::from(decl.name.as_str()),
                location,
            },
        ],
        range: Range {
            start: location,
            end: location,
        },
    };*/

    let pd_node = root
        .children
        .iter_mut()
        .filter(|a| a.tag_name() == "protection_domain")
        .find(|a| a.attribute("name").unwrap() == program.pd_name)
        .unwrap();

    pd_node.children.push(node);
    //pd_node.children.push(setvar);
}

/*/// Auto-emit `setvar` candidates for one mapping, by naming convention.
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
}*/

/// Map a channel's buffer region into both endpoint PDs (#239), at the
/// vaddrs `materialize` allocated, with the region-name setvar candidates
/// (`<region>_vaddr`/`_paddr`/`_size` — pruned like mapping setvars when
/// the ELF doesn't reference them). Both ends get `rw`: the receive path
/// also writes (slot flags are cleared on `read_next`).
fn lower_buffer_maps(root: &mut FiduciaNode, ch: &ChannelDecl, layout: &VaddrLayout) {
    let Some(buffer) = &ch.buffer else { return };
    let region = buffer.region.as_str();
    for pd_name in [ch.sender.as_str(), ch.receiver.as_str()] {
        let Some(&addr) = layout.buffer_vaddrs.get(&(pd_name, region)) else {
            continue; // self-loop second endpoint, or unresolved region
        };

        let Some(pd) = root
            .children
            .iter_mut()
            .filter(|a| a.tag_name() == "protection_domain")
            .find(|a| a.attribute("name").unwrap() == pd_name)
        else {
            continue;
        };

        // A self-loop channel visits the PD twice; map once.
        if pd
            .children
            .iter()
            .filter(|a| a.tag_name() == "map")
            .any(|m| m.attribute("mr") == Some(region))
        {
            continue;
        }

        let location = SdfLocation { row: 0, col: 0 };
        let node = FiduciaNode {
            tag_name: Arc::from("map"),
            children: vec![],
            attributes: vec![
                SdfAttribute {
                    name: Arc::from("mr"),
                    value: Arc::from(buffer.region.as_str()),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("vaddr"),
                    value: Arc::from(addr.to_string()),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("perms"),
                    value: Arc::from(Permission::RW.as_str()),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("setvar_vaddr"),
                    value: Arc::from(format!("{region}_vaddr")),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("setvar_size"),
                    value: Arc::from(format!("{region}_size")),
                    location,
                },
            ],
            range: Range {
                start: location,
                end: location,
            },
        };

        /*let setvar = FiduciaNode {
            tag_name: Arc::from("setvar"),
            children: vec![],
            attributes: vec![
                SdfAttribute {
                    name: Arc::from("symbol"),
                    value: Arc::from(format!("{}_paddr", region)),
                    location,
                },
                SdfAttribute {
                    name: Arc::from("region_paddr"),
                    value: Arc::from(buffer.region.as_str()),
                    location,
                },
            ],
            range: Range {
                start: location,
                end: location,
            },
        };*/

        pd.children.push(node);
        //pd.children.push(setvar);
    }
}

/// Drop mapping-derived setvar candidates whose symbol does not exist in the
/// PD's compiled ELF, located via `search_paths`.
///
/// Channel-ID setvars (`SysSetVarKind::Id`) are kept unconditionally — they
/// are required by the generated event-dispatch code, so a missing symbol
/// there should still fail loudly in `microkit_tool::build`.
/*pub fn prune_missing_setvars(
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
            matches!(sv.kind, microkit_tool::sdf::SysSetVarKind::Id { .. })
                || elf.find_symbol(&sv.symbol).is_ok()
        });
    }
    Ok(())
}*/

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use microkit_tool::argparse::Args;
    use microkit_tool::sdk::Sdk;

    use super::*;
    use crate::ast::Fiducia;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::materialize::materialize;
    use crate::pass::resolve::resolve;
    use crate::pass::symtab::build as build_symtab;

    fn config() -> Config {
        let sdk = Sdk::discover().unwrap();
        let args = Args {
            sdf_path: PathBuf::new(),
            board: "qemu_virt_aarch64".to_string(),
            config: "debug".to_string(),
            report_path: PathBuf::new(),
            capdl_json_path: None,
            viper_output_dir: None,
            output_path: PathBuf::new(),
            search_paths: vec![],
            requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
            override_kernel: None,
        };
        Config::build_kernel_config(&args, &sdk).unwrap()
    }

    #[test]
    fn test_lower_memory_region() {
        let config = config();
        let system = parse_system(
            "ProtectionDomain pd1(100, 32, 1000, 100000);Low MemoryRegion mr1(0x1000);",
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: Vec::new(),
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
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
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        assert_eq!(sdf.protection_domains.len(), 1);
        assert_eq!(sdf.protection_domains[0].name, "pd1");
        assert_eq!(sdf.protection_domains[0].sched_params.priority, 100);
        assert_eq!(sdf.protection_domains[0].sched_params.budget, 1000);
        assert_eq!(sdf.protection_domains[0].sched_params.period, 100000);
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
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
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
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        assert_eq!(sdf.channels.len(), 1);
        assert!(
            sdf.channels[0].end_a.pp,
            "Sync channel end should have pp=true"
        );
        assert!(
            !sdf.channels[0].end_b.pp,
            "Sync channel end should have pp=false"
        );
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
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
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
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
        let sdf = lower(&config, &fiducia, &layout).unwrap();

        let setvars = &sdf.protection_domains[0].setvars;
        assert_eq!(setvars.len(), 2);
        assert_eq!(setvars[0].symbol, "buffer_vaddr");
        /*assert!(
            matches!(setvars[0].kind, SysSetVarKind::Vaddr { address } if address == 0x2_000_000)
        );*/
        //assert_eq!(setvars[1].symbol, "buffer_paddr");
        //assert!(matches!(setvars[1].kind, SysSetVarKind::Paddr { ref region } if region == "mr1"));
        assert_eq!(setvars[1].symbol, "buffer_size");
        //assert!(matches!(setvars[2].kind, SysSetVarKind::Size { ref mr } if mr == "mr1"));*/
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
            foreign: Vec::new(),
        };
        let symtab = build_symtab(&fiducia).unwrap();
        resolve(&symtab).unwrap();
        let layout = materialize(&symtab).unwrap();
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
            // assert!(symbols.contains(&"ring_paddr")); TODO: move C compilation before SDF parsing
            // and detect which setvars are used to add before SDF parsing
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
            foreign: Vec::new(),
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
            foreign: Vec::new(),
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
            foreign: Vec::new(),
        };
        assert!(allocate_channel_and_irq_ids(&fiducia).is_err());
    }
}
