//! Channel/IRQ id allocation pass.
//!
//! Runs **last** in the front-end — after [`resolve`](super::resolve),
//! [`validate`](super::validate) and [`typecheck`](super::typecheck) — so ids
//! are only handed out for a clean AST (no numbering of channels a check would
//! reject). The ids are written into [`System::channel_ids`], completing the
//! AST: after this pass everything is decided except physical addresses, which
//! `microkit_tool` chooses at image-generation time.
//!
//! All three downstream consumers read the allocated ids off the AST rather
//! than re-deriving them, so they can never disagree:
//! [`codegen::lower`](crate::codegen::lower) (SDF/image),
//! [`emit::sdf::lower`](crate::emit::sdf) (SDF IR/XML) and the C emitter
//! ([`emit::c`](crate::emit::c)).

use crate::parser::allocator::ChannelIdAllocator;
use crate::parser::ast::System;

/// Allocate per-PD channel and IRQ ids, writing them onto the AST endpoints:
/// each channel's `sender`/`receiver` [`Endpoint::id`](crate::parser::Endpoint)
/// and each PD's [`ProtectionDomainDecl::irq_id`](crate::parser::ProtectionDomainDecl).
///
/// Traversal order fixes the numbering and must stay stable, since ids are
/// baked into generated artifacts: IRQ ids first (one per PD with `irq` set,
/// in `protection_domains` order), then channel endpoint ids (sender then
/// receiver, in `channels` order). All ids for a PD draw from one shared
/// [`ChannelIdAllocator`], mirroring the single allocator `codegen::lower`
/// used before ids moved onto the AST.
pub fn allocate_channel_ids(system: &mut System) {
    let mut allocator = ChannelIdAllocator::new();

    for pd in &mut system.protection_domains {
        pd.irq_id = if pd.irq.is_some() {
            allocator.allocate_for_pd(&pd.name)
        } else {
            None
        };
    }
    for ch in &mut system.channels {
        ch.sender.id = allocator.allocate_for_pd(&ch.sender.pd);
        ch.receiver.id = allocator.allocate_for_pd(&ch.receiver.pd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    fn ids_of(src: &str) -> System {
        let mut system = parse_system(src).unwrap();
        allocate_channel_ids(&mut system);
        system
    }

    #[test]
    fn allocates_in_pd_then_channel_order() {
        // pd1 has an IRQ, so its IRQ id (0) is allocated before either
        // channel endpoint id — mirroring the historical `codegen::lower`
        // PD-then-channel walk.
        let system = ids_of(
            "ProtectionDomain pd1(100, 32);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        );
        let pd1 = &system.protection_domains[0];
        let pd2 = &system.protection_domains[1];
        let ch1 = &system.channels[0];

        assert_eq!(pd1.irq_id, Some(0));
        assert_eq!(pd2.irq_id, None);
        // ch1: pd1 is the sender (id 1, after its IRQ 0), pd2 the receiver (id 0).
        assert_eq!(ch1.sender.pd, "pd1");
        assert_eq!(ch1.sender.id, Some(1));
        assert_eq!(ch1.receiver.pd, "pd2");
        assert_eq!(ch1.receiver.id, Some(0));
    }

    #[test]
    fn is_deterministic() {
        let src = "ProtectionDomain pd1(100, 32);\n\
                   ProtectionDomain pd2(200);\n\
                   Chan ch1 = pd1 <-> pd2;";
        let first = ids_of(src);
        let second = ids_of(src);

        assert_eq!(
            first.protection_domains[0].irq_id,
            second.protection_domains[0].irq_id
        );
        assert_eq!(first.channels[0].sender.id, second.channels[0].sender.id);
        assert_eq!(
            first.channels[0].receiver.id,
            second.channels[0].receiver.id
        );
    }

    #[test]
    fn reallocation_does_not_shift_ids() {
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system);
        // Running again (fresh allocator each call) must reproduce the ids.
        allocate_channel_ids(&mut system);
        assert_eq!(system.channels[0].sender.id, Some(0));
        assert_eq!(system.channels[0].receiver.id, Some(0));
    }
}
