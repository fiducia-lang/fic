//! Lowering pass - converts parsed AST to System IR

use crate::allocator::ChannelIdAllocator;
use crate::parser::{ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, Program, ProtectionDomainDecl};
use crate::sdf::*;

/// Lowers a parsed Program to the System IR
pub fn lower(program: &Program) -> System {
    let mut system = System::new();
    let mut channel_id_allocator = ChannelIdAllocator::new();

    for decl in &program.declarations {
        match decl {
            Declaration::MemoryRegion(mr) => {
                lower_memory_region(&mut system, mr);
            }
            Declaration::ProtectionDomain(pd) => {
                lower_protection_domain(&mut system, pd);
            }
            Declaration::Channel(ch) => {
                lower_channel(&mut system, &mut channel_id_allocator, ch);
            }
            Declaration::System(_) => {
                // System declaration is informational; PDs are already added
            }
        }
    }

    system
}

fn lower_memory_region(system: &mut System, decl: &MemoryRegionDecl) {
    let page_size = decl
        .page_size
        .and_then(|ps| PageSize::from_hex(ps).ok())
        .unwrap_or(PageSize::Small);

    let mr = MemoryRegion::new(
        decl.name.clone(),
        decl.page_count,
        page_size,
        decl.phys_addr,
        decl.security_label,
    );

    system.memory_regions.push(mr);
}

fn lower_protection_domain(system: &mut System, decl: &ProtectionDomainDecl) {
    let program_image = format!("{}.elf", decl.name);
    let budget = decl.budget.unwrap_or(1000);
    let period = decl.period.unwrap_or(budget);

    let pd = ProtectionDomain::new(
        decl.name.clone(),
        decl.priority,
        program_image,
        budget,
        period,
    );

    system.protection_domains.push(pd);
}

fn lower_channel(
    system: &mut System,
    allocator: &mut ChannelIdAllocator,
    decl: &ChannelDecl,
) {
    let id_a = allocator.allocate_for_pd(&decl.pd_a).unwrap_or(0);
    let id_b = allocator.allocate_for_pd(&decl.pd_b).unwrap_or(0);

    let is_sync = matches!(decl.kind, ChannelKind::SyncUni);

    let channel = Channel {
        end_a: ChannelEnd {
            pd: decl.pd_a.clone(),
            id: id_a,
            pp: is_sync,
        },
        end_b: ChannelEnd {
            pd: decl.pd_b.clone(),
            id: id_b,
            pp: is_sync,
        },
    };

    system.channels.push(channel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse;

    #[test]
    fn test_lower_memory_region() {
        let input = "Low MemoryRegion mr1 = new MemoryRegion(10, 0x1000);";
        let program = parse(input).unwrap();
        let system = lower(&program);

        assert_eq!(system.memory_regions.len(), 1);
        assert_eq!(system.memory_regions[0].name, "mr1");
        assert_eq!(system.memory_regions[0].page_count, 10);
        assert_eq!(system.memory_regions[0].security_level, SecurityLabel::Low);
    }

    #[test]
    fn test_lower_protection_domain() {
        let input = "ProtectionDomain pd1 = new ProtectionDomain(100, 1000, 100000);";
        let program = parse(input).unwrap();
        let system = lower(&program);

        assert_eq!(system.protection_domains.len(), 1);
        assert_eq!(system.protection_domains[0].name, "pd1");
        assert_eq!(system.protection_domains[0].priority, 100);
        assert_eq!(system.protection_domains[0].budget, 1000);
        assert_eq!(system.protection_domains[0].period, 100000);
    }

    #[test]
    fn test_lower_channel() {
        let input = r#"
ProtectionDomain pd1 = new ProtectionDomain(100);
ProtectionDomain pd2 = new ProtectionDomain(200);
Chan ch1 = pd1 <-> pd2;
"#;
        let program = parse(input).unwrap();
        let system = lower(&program);

        assert_eq!(system.protection_domains.len(), 2);
        assert_eq!(system.channels.len(), 1);
        assert_eq!(system.channels[0].end_a.pd, "pd1");
        assert_eq!(system.channels[0].end_b.pd, "pd2");
    }

    #[test]
    fn test_lower_sync_channel() {
        let input = r#"
ProtectionDomain pd1 = new ProtectionDomain(100);
ProtectionDomain pd2 = new ProtectionDomain(200);
Sync Chan ch1 = pd1 --> pd2;
"#;
        let program = parse(input).unwrap();
        let system = lower(&program);

        assert_eq!(system.channels.len(), 1);
        assert!(system.channels[0].end_a.pp, "Sync channel should have pp=true");
        assert!(system.channels[0].end_b.pp, "Sync channel should have pp=true");
    }
}
