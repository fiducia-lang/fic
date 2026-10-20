//! Layout: each mapping's virtual address, allocated per protection domain
//! over the environment's mappings once every program is resolved.
//!
//! A pinned vaddr must be aligned to its region's page size; every other
//! mapping of the program, then every buffer of a channel the PD ends,
//! gets the next free, aligned range from a bump allocator that skips the
//! pinned ones. Mapping ranges may not overlap. A misaligned or
//! overlapping vaddr, or an address space run out, is an ordinary
//! diagnostic, not a backend failure.

use std::collections::HashMap;
use std::ops::Range;

use crate::error::Diagnostic;

use super::id::{ChanId, Idx, MappingId, PdId};
use super::Env;

/// Allocate every unpinned mapping's vaddr, in PD order, and check the
/// pinned ones.
pub(super) fn allocate(env: &mut Env, errors: &mut Vec<Diagnostic>) {
    // A buffer's mappings, to the channel they belong to.
    let buffers: HashMap<MappingId, ChanId> = env
        .chans
        .iter_enumerated()
        .filter_map(|(id, ch)| ch.buffer.as_ref().map(|b| (id, b)))
        .flat_map(|(id, b)| [(b.sender, id), (b.receiver, id)])
        .collect();
    for pd in (0..env.pds.len()).map(PdId::new) {
        let (own, bufs): (Vec<MappingId>, Vec<MappingId>) = env
            .mappings
            .iter_enumerated()
            .filter(|(_, m)| m.pd == pd)
            .map(|(id, _)| id)
            .partition(|id| !buffers.contains_key(id));
        allocate_pd(env, pd, &own, &bufs, &buffers, errors);
    }
}

/// One PD's vaddrs: check the pinned ones' alignment, allocate the rest of
/// its `own` mappings, then its channel `buffers`, and detect overlapping
/// mappings.
fn allocate_pd(
    env: &mut Env,
    pd: PdId,
    own: &[MappingId],
    bufs: &[MappingId],
    buffers: &HashMap<MappingId, ChanId>,
    errors: &mut Vec<Diagnostic>,
) {
    let pd_name = env.pds[pd].name.clone();
    let file = env
        .programs
        .iter()
        .find(|p| p.pd == pd)
        .map(|p| p.file.clone());
    let region_size = |env: &Env, m: MappingId| env.mrs[env.mappings[m].region].size.value();

    let mut needs_allocation = !bufs.is_empty();
    for &id in own {
        let m = &env.mappings[id];
        if !m.pinned {
            needs_allocation = true;
            continue;
        }
        let page_size = env.mrs[m.region].page_size;
        if !m.vaddr.is_multiple_of(page_size.value()) {
            errors.push(Diagnostic::at(
                format!(
                    "mapping '{}' in PD '{pd_name}': vaddr {:#x} is not aligned to page size {page_size}",
                    m.name, m.vaddr
                ),
                m.span.clone(),
                file.clone().expect("a written mapping is its program's"),
            ));
        }
    }

    if needs_allocation {
        let mut allocator = VAddrAllocator::new(
            VAddrAllocator::DEFAULT_BASE,
            VAddrAllocator::DEFAULT_USER_TOP,
            VAddrAllocator::DEFAULT_STACK_SIZE,
        );
        for &id in own {
            if env.mappings[id].pinned {
                allocator.register(env.mappings[id].vaddr, region_size(env, id));
            }
        }
        for &id in own {
            if env.mappings[id].pinned {
                continue;
            }
            let page_size = env.mrs[env.mappings[id].region].page_size.value();
            match allocator.allocate(region_size(env, id), page_size) {
                Some(addr) => env.mappings[id].vaddr = addr,
                None => errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{pd_name}': failed to allocate vaddr (out of address space)",
                        env.mappings[id].name
                    ),
                    env.mappings[id].span.clone(),
                    file.clone().expect("a written mapping is its program's"),
                )),
            }
        }
        // Buffers after the mappings, so they never collide with them.
        // Errors point at the channel in the `.fis`: there is no mapping.
        for &id in bufs {
            let page_size = env.mrs[env.mappings[id].region].page_size.value();
            if let Some(addr) = allocator.allocate(region_size(env, id), page_size) {
                env.mappings[id].vaddr = addr;
            } else {
                let ch = &env.chans[buffers[&id]];
                errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': failed to allocate vaddr for buffer region '{}' in PD '{pd_name}' (out of address space)",
                        ch.name, env.mappings[id].name
                    ),
                    ch.span.clone(),
                    env.file.clone(),
                ));
            }
        }
    }

    let Some(file) = file else { return };
    let ranges: Vec<(u64, u64, &str, Range<usize>)> = own
        .iter()
        .map(|&id| {
            let m = &env.mappings[id];
            (
                m.vaddr,
                m.vaddr + region_size(env, id),
                m.name.as_str(),
                m.span.clone(),
            )
        })
        .collect();
    check_overlaps(&pd_name, &file, &ranges, errors);
}

/// Report an error for each mapping whose vaddr range overlaps an earlier one.
fn check_overlaps(
    pd_name: &str,
    file: &str,
    ranges: &[(u64, u64, &str, Range<usize>)],
    errors: &mut Vec<Diagnostic>,
) {
    let mut reported = vec![false; ranges.len()];
    for j in 1..ranges.len() {
        for i in 0..j {
            if reported[j] {
                break;
            }
            let (a_start, a_end, a_name, _) = &ranges[i];
            let (b_start, b_end, b_name, b_span) = &ranges[j];
            if a_end > b_start && b_end > a_start {
                errors.push(Diagnostic::at(
                    format!(
                        "PD '{pd_name}': mapping '{b_name}' [{b_start:#x}..{b_end:#x}) overlaps with mapping '{a_name}' [{a_start:#x}..{a_end:#x})"
                    ),
                    b_span.clone(),
                    file.to_owned(),
                ));
                reported[j] = true;
            }
        }
    }
}

/// A contiguous virtual address range `[start, end)`.
#[derive(Debug, Clone)]
struct VAddrRange {
    start: u64,
    end: u64, // Exclusive
}

impl VAddrRange {
    /// Create a new range from `start` (inclusive) to `end` (exclusive).
    fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    /// Check if this range overlaps with another.
    fn overlaps(&self, other: &VAddrRange) -> bool {
        !(self.end <= other.start || other.end <= self.start)
    }
}

/// Bump allocator for virtual addresses within a single protection domain.
///
/// Allocates aligned, non-overlapping ranges between `base_addr` and
/// `user_top - stack_size`.
#[derive(Debug, Clone)]
struct VAddrAllocator {
    max_addr: u64,
    current_addr: u64,
    allocated_ranges: Vec<VAddrRange>,
}

impl VAddrAllocator {
    /// Default base address for PD address spaces (1 GiB).
    const DEFAULT_BASE: u64 = 0x4000_0000;
    /// `AArch64` user address space limit (128 TB).
    const DEFAULT_USER_TOP: u64 = 0x8000_0000_0000;
    /// Default stack reservation (16 KiB).
    const DEFAULT_STACK_SIZE: u64 = 0x4000;

    /// Create a new allocator for the given address space bounds.
    fn new(base_addr: u64, user_top: u64, stack_size: u64) -> Self {
        Self {
            max_addr: user_top - stack_size,
            current_addr: base_addr,
            allocated_ranges: Vec::new(),
        }
    }

    /// Allocate a virtual address range.
    ///
    /// # Arguments
    /// * `size` - Size in bytes to allocate
    /// * `alignment` - Required alignment (must be power of 2)
    ///
    /// # Returns
    /// `Some(vaddr)` if allocation succeeds, `None` if out of space.
    fn allocate(&mut self, size: u64, alignment: u64) -> Option<u64> {
        loop {
            // Align current address
            if !self.current_addr.is_multiple_of(alignment) {
                self.current_addr = ((self.current_addr / alignment) + 1) * alignment;
            }

            // Check if we have space
            if self.current_addr + size > self.max_addr {
                return None;
            }

            let vaddr = self.current_addr;
            let new_range = VAddrRange::new(vaddr, vaddr + size);

            // If overlapping a registered range, skip past it and retry
            if let Some(conflict) = self.allocated_ranges.iter().find(|r| new_range.overlaps(r)) {
                self.current_addr = conflict.end;
                continue;
            }

            // Record allocation
            self.allocated_ranges.push(new_range);
            self.current_addr = vaddr + size;

            return Some(vaddr);
        }
    }

    /// Register an externally-specified range as occupied (for explicit vaddrs).
    fn register(&mut self, start: u64, size: u64) {
        self.allocated_ranges
            .push(VAddrRange::new(start, start + size));
    }
}

#[cfg(test)]
mod allocate_tests {
    use super::*;

    #[test]
    fn test_vaddr_range_overlaps() {
        let r1 = VAddrRange::new(0x1000, 0x2000);
        let r2 = VAddrRange::new(0x1500, 0x2500);
        let r3 = VAddrRange::new(0x2000, 0x3000);
        let r4 = VAddrRange::new(0x3000, 0x4000);

        assert!(r1.overlaps(&r2));
        assert!(r2.overlaps(&r1));
        assert!(!r1.overlaps(&r3)); // Adjacent, not overlapping
        assert!(!r1.overlaps(&r4));
    }

    #[test]
    fn test_vaddr_allocator_basic() {
        let mut allocator = VAddrAllocator::new(0x0020_0000, 0x8000_0000, 4096);

        // Allocate 4KB page
        let vaddr1 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr1, Some(0x0020_0000));

        // Allocate another 4KB page
        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x0020_1000));
    }

    #[test]
    fn test_vaddr_allocator_alignment() {
        let mut allocator = VAddrAllocator::new(0x0020_0000, 0x8000_0000, 4096);

        // Allocate with 2MB alignment
        let vaddr = allocator.allocate(0x0020_0000, 0x0020_0000);
        assert_eq!(vaddr, Some(0x0020_0000)); // Already aligned

        // Allocate 4KB after 2MB region
        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x0040_0000));
    }

    #[test]
    fn test_vaddr_allocator_overflow() {
        let mut allocator = VAddrAllocator::new(0x0020_0000, 0x0030_0000, 4096); // Only ~1MB space

        // Try to allocate 2MB (should fail)
        let vaddr = allocator.allocate(0x0020_0000, 0x1000);
        assert_eq!(vaddr, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::tree::built;
    use crate::rast::{ChanId, Env, Idx, MappingId};

    fn vaddr(env: &Env, mapping: usize) -> u64 {
        env.mappings[MappingId::new(mapping)].vaddr
    }

    #[test]
    fn allocates_missing_vaddrs_in_source_order() {
        let (env, _, _) = built(
            "MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x2000);\nProtectionDomain pd1(100);",
            &[("pd1", "Mapping m1(mr1, \"rw\");\nMapping m2(mr2, \"rw\");")],
        )
        .unwrap();
        assert_eq!(vaddr(&env, 0), VAddrAllocator::DEFAULT_BASE);
        assert_eq!(vaddr(&env, 1), VAddrAllocator::DEFAULT_BASE + 0x1000);
    }

    #[test]
    fn skips_pinned_vaddrs_when_allocating() {
        let fi = format!(
            "Mapping m1(mr1, {:#x}, \"rw\");\nMapping m2(mr2, \"rw\");",
            VAddrAllocator::DEFAULT_BASE
        );
        let (env, _, _) = built(
            "MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x1000);\nProtectionDomain pd1(100);",
            &[("pd1", &fi)],
        )
        .unwrap();
        assert_eq!(vaddr(&env, 1), VAddrAllocator::DEFAULT_BASE + 0x1000);
    }

    #[test]
    fn rejects_overlapping_vaddrs() {
        let err = built(
            "MemoryRegion mr1(0x2000);\nMemoryRegion mr2(0x2000);\nProtectionDomain pd1(100);",
            &[(
                "pd1",
                "Mapping m1(mr1, 0x1000, \"rw\");\nMapping m2(mr2, 0x2000, \"rw\");",
            )],
        )
        .unwrap_err();
        assert!(err
            .0
            .iter()
            .any(|d| d.to_string().contains("overlaps with mapping 'm1'")));
    }

    #[test]
    fn a_buffer_is_allocated_in_both_endpoints() {
        let (env, _, _) = built(
            "MemoryRegion ring(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan c = a --> b via ring;",
            &[],
        )
        .unwrap();
        let buffer = env.chans[ChanId::new(0)].buffer.as_ref().expect("buffered");
        assert_eq!(
            env.mappings[buffer.sender].vaddr,
            VAddrAllocator::DEFAULT_BASE
        );
        assert_eq!(
            env.mappings[buffer.receiver].vaddr,
            VAddrAllocator::DEFAULT_BASE
        );
    }

    #[test]
    fn buffer_allocation_avoids_pinned_mappings() {
        let fi = format!(
            "Mapping s(scratch, {:#x}, \"rw\");",
            VAddrAllocator::DEFAULT_BASE
        );
        let (env, _, _) = built(
            "MemoryRegion ring(0x1000);\n\
             MemoryRegion scratch(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan c = a --> b via ring;",
            &[("a", &fi)],
        )
        .unwrap();
        let buffer = env.chans[ChanId::new(0)].buffer.as_ref().expect("buffered");
        // a's buffer skips past the pinned mapping; b's starts at the base.
        assert_eq!(
            env.mappings[buffer.sender].vaddr,
            VAddrAllocator::DEFAULT_BASE + 0x1000
        );
        assert_eq!(
            env.mappings[buffer.receiver].vaddr,
            VAddrAllocator::DEFAULT_BASE
        );
    }

    #[test]
    fn rejects_a_misaligned_pinned_vaddr() {
        let err = built(
            "MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);",
            &[("pd1", "Mapping m(buf, 0x1001, \"rw\");")],
        )
        .unwrap_err();
        assert!(err.0.iter().any(|d| d.to_string().contains("not aligned")));
        assert!(built(
            "MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);",
            &[("pd1", "Mapping m(buf, 0x1000, \"rw\");")],
        )
        .is_ok());
    }
}
