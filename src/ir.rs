//! IR lowering pass — converts a parsed AST into the internal [`SDF`] IR.
//!
//! This is one of two parallel paths from the AST:
//! - [`lower`] (this module) — AST → [`SDF`] IR, Config-free, the future path
//! - [`crate::lower`] — AST → `microkit_tool::SystemDescription`, current path (to be deprecated)
//!
//! The [`SDF`] IR is target-independent and can be serialised to XML via
//! [`crate::xml::write_system_xml`] or used for inspection with `--emit=ir`.

use crate::parser::allocator::ChannelIdAllocator;
use crate::parser::{ChannelDecl, ChannelKind, Declaration, Fiducia};
use crate::sdf::{
    Channel as SdfChannel, ChannelEnd as SdfChannelEnd, Irq as SdfIrq, IrqTrigger,
    Mapping as SdfMapping, MemoryRegion as SdfMemoryRegion, ProtectionDomain as SdfPD, SDF,
};

/// Lower a parsed [`Fiducia`] to the internal [`SDF`] IR.
///
/// Config-free — does not require `MICROKIT_SDK`. Suitable for offline tooling
/// and IR inspection. The resulting [`SDF`] can be serialised to SDF XML via
/// [`crate::xml::write_system_xml`].
pub fn lower(fiducia: &Fiducia) -> SDF {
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
                lower_channel(&mut sdf, &mut channel_id_allocator, ch);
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

fn lower_channel(sdf: &mut SDF, allocator: &mut ChannelIdAllocator, ch: &ChannelDecl) {
    if let Some(id_a) = allocator.allocate_for_pd(&ch.sender) {
        if let Some(id_b) = allocator.allocate_for_pd(&ch.receiver) {
            let is_sync = matches!(ch.kind, ChannelKind::SyncUni);
            sdf.channels.push(SdfChannel {
                end_a: SdfChannelEnd {
                    pd: ch.sender.clone(),
                    id: id_a,
                    pp: is_sync,
                },
                end_b: SdfChannelEnd {
                    pd: ch.receiver.clone(),
                    id: id_b,
                    pp: is_sync,
                },
            });
        }
    }
}
