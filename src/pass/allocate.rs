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

/// Allocate per-PD channel and IRQ ids for `system`, storing them in
/// [`System::channel_ids`].
///
/// Traversal order fixes the numbering and must stay stable, since ids are
/// baked into generated artifacts: IRQ ids first (one per PD with `irq` set,
/// in `protection_domains` order), then channel endpoint ids (sender then
/// receiver, in `channels` order). All ids for a PD draw from one shared
/// [`ChannelIdAllocator`], mirroring the single allocator `codegen::lower`
/// used before ids moved onto the AST.
pub fn allocate_channel_ids(system: &mut System) {
    let mut allocator = ChannelIdAllocator::new();
    let ids = &mut system.channel_ids;
    ids.clear();

    for pd in &system.protection_domains {
        if pd.irq.is_some() {
            if let Some(id) = allocator.allocate_for_pd(&pd.name) {
                ids.set_irq(&pd.name, id);
            }
        }
    }
    for ch in &system.channels {
        if let Some(id) = allocator.allocate_for_pd(&ch.sender) {
            ids.set_channel(&ch.sender, &ch.name, id);
        }
        if let Some(id) = allocator.allocate_for_pd(&ch.receiver) {
            ids.set_channel(&ch.receiver, &ch.name, id);
        }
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
        let ids = &system.channel_ids;

        assert_eq!(ids.irq_id("pd1"), Some(0));
        assert_eq!(ids.channel_id("pd1", "ch1"), Some(1));
        assert_eq!(ids.channel_id("pd2", "ch1"), Some(0));
        assert_eq!(ids.irq_id("pd2"), None);
        assert_eq!(ids.channel_id("pd1", "nonexistent"), None);
    }

    #[test]
    fn is_deterministic() {
        let src = "ProtectionDomain pd1(100, 32);\n\
                   ProtectionDomain pd2(200);\n\
                   Chan ch1 = pd1 <-> pd2;";
        let first = ids_of(src);
        let second = ids_of(src);

        assert_eq!(
            first.channel_ids.irq_id("pd1"),
            second.channel_ids.irq_id("pd1")
        );
        assert_eq!(
            first.channel_ids.channel_id("pd1", "ch1"),
            second.channel_ids.channel_id("pd1", "ch1")
        );
        assert_eq!(
            first.channel_ids.channel_id("pd2", "ch1"),
            second.channel_ids.channel_id("pd2", "ch1")
        );
    }

    #[test]
    fn reallocation_clears_stale_ids() {
        let mut system = parse_system(
            "ProtectionDomain pd1(100);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        allocate_channel_ids(&mut system);
        // Running again must not accumulate duplicates or shift ids.
        allocate_channel_ids(&mut system);
        assert_eq!(system.channel_ids.channel_id("pd1", "ch1"), Some(0));
        assert_eq!(system.channel_ids.channel_id("pd2", "ch1"), Some(0));
    }
}
