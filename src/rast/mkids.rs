//! Microkit's ids: each PD's notification slots, allocated right after
//! the vaddrs and before the tree is built. Not the language's ids
//! (`base/id.rs`).
//!
//! A PD's IRQ and the channel ends it holds share one id space, Microkit's
//! per-PD 0..=62 (what `notified(ch)` receives), so they come from one
//! counter per PD: every IRQ first, in PD order, then each channel's sender
//! end and receiver end, in channel order. The ids are constants in the
//! generated C, as the vaddrs are; nothing is patched at load time. Names
//! that resolve to nothing are skipped here and reported where they are
//! resolved.
//!
//! **Deprecated.** These ids are Microkit's low-level notification slots,
//! not the language's: they live in `rast` only because the C backend needs
//! them.

use std::collections::HashMap;

use crate::ast::Fiducia;
use crate::base::{IdVec, Idx, PdId};
use crate::error::Diagnostic;

use super::env::Names;

/// The highest id Microkit gives a PD's channel or IRQ.
const MAX_ID: u32 = 62;

/// The ids [`allocate`] gave out.
#[derive(Debug, Default)]
pub(super) struct Ids {
    /// Each PD's IRQ id, for a PD with an IRQ.
    pub irqs: HashMap<PdId, u32>,
    /// Each channel's `(sender, receiver)` ids, by its AST position.
    pub ends: HashMap<usize, (u32, u32)>,
}

/// Allocate every PD's IRQ and channel-end ids.
pub(super) fn allocate(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) -> Ids {
    let system = &fiducia.system;
    let file = &system.filename;
    let mut next: IdVec<PdId, u32> = system.protection_domains.iter().map(|_| 0).collect();
    let mut take = |pd: PdId| {
        let id = next[pd];
        next[pd] += 1;
        (id <= MAX_ID).then_some(id)
    };
    let mut ids = Ids::default();
    for (pd, decl) in system.protection_domains.iter().enumerate() {
        if decl.irq.is_none() {
            continue;
        }
        let pd = PdId::new(pd);
        match take(pd) {
            Some(id) => {
                ids.irqs.insert(pd, id);
            }
            None => errors.push(Diagnostic::at(
                format!(
                    "protection domain '{}': too many channels/IRQs (max {})",
                    decl.name,
                    MAX_ID + 1
                ),
                decl.span.clone(),
                file.clone(),
            )),
        }
    }
    for (index, ch) in system.channels.iter().enumerate() {
        let (Some(&sender), Some(&receiver)) = (
            names.pds.get(ch.sender.as_str()),
            names.pds.get(ch.receiver.as_str()),
        ) else {
            continue;
        };
        match (take(sender), take(receiver)) {
            (Some(s), Some(r)) => {
                ids.ends.insert(index, (s, r));
            }
            _ => errors.push(Diagnostic::at(
                format!(
                    "channel '{}': too many channels/IRQs for a protection domain (max {})",
                    ch.name,
                    MAX_ID + 1
                ),
                ch.span.clone(),
                file.clone(),
            )),
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use crate::base::{ChanId, Idx, PdId};
    use crate::rast::env::built;

    /// Each channel's `(sender, receiver)` ids.
    fn ends(fis: &str) -> Vec<(u32, u32)> {
        let env = built(fis, &[]).expect("builds").0;
        env.chans
            .iter()
            .map(|c| (c.sender.id, c.receiver.id))
            .collect()
    }

    #[test]
    fn each_pd_counts_its_own_ids() {
        let fis = "ProtectionDomain a(10); ProtectionDomain b(20); ProtectionDomain c(30);
             Chan ab = a <-> b; Chan ac = a <-> c;";
        assert_eq!(ends(fis), vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn an_irq_and_the_channels_share_one_id_space_irq_first() {
        let fis = "ProtectionDomain a(10, 0); ProtectionDomain b(20);
             Chan ab = a <-> b;";
        let env = built(fis, &[]).expect("builds").0;
        assert_eq!(env.irq_ids[PdId::new(0)], Some(0));
        assert_eq!(env.irq_ids[PdId::new(1)], None);
        let ab = &env.chans[ChanId::new(0)];
        assert_eq!((ab.sender.id, ab.receiver.id), (1, 0));
    }

    #[test]
    fn a_pd_has_at_most_63_ids() {
        // Two channels per partner: 64 ends on `a` from 33 PDs, within
        // `PdId::MAX`.
        let mut fis = String::from("ProtectionDomain a(10);\n");
        for i in 0..32 {
            let (x, y) = (2 * i, 2 * i + 1);
            let _ = writeln!(
                fis,
                "ProtectionDomain b{i}(20);\nChan ch{x} = a <-> b{i};\nChan ch{y} = a <-> b{i};"
            );
        }
        let e = built(&fis, &[]).expect_err("64 ends on a").to_string();
        assert!(
            e.contains("channel 'ch63': too many channels/IRQs for a protection domain (max 63)"),
            "{e}"
        );
        assert_eq!(e.matches("too many").count(), 1, "{e}");
    }
}
