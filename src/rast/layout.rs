//! Layout: each mapping's and channel buffer's virtual address, allocated
//! per protection domain before the tree is built.
//!
//! A pinned vaddr must be aligned to its region's page size; every other
//! mapping, then every buffer of a channel the PD ends, gets the next free,
//! aligned range from a bump allocator that skips the pinned ones. Mapping
//! ranges may not overlap. A missing, misaligned or overlapping vaddr is an
//! ordinary diagnostic, not a backend failure. Names that resolve to
//! nothing are skipped here and reported where they are resolved.

use std::collections::HashMap;
use std::ops::Range;

use crate::ast::{ChannelDecl, Fiducia, MemoryRegionDecl, Program};
use crate::error::Diagnostic;

use super::id::{Idx, PdId};
use super::tree::Names;

/// The vaddrs [`layout`] allocated, keyed by name.
#[derive(Debug, Default)]
pub(super) struct Vaddrs<'s> {
    /// `(pd, mapping)` → its vaddr.
    pub mappings: HashMap<(PdId, &'s str), u64>,
    /// `(pd, region)` → the vaddr of a channel buffer the PD ends; a region
    /// backs at most one channel and is not also mapped explicitly.
    pub buffers: HashMap<(PdId, &'s str), u64>,
}

/// Allocate every PD's vaddrs, in PD declaration order.
pub(super) fn layout<'s>(
    fiducia: &'s Fiducia,
    names: &Names<'s>,
    errors: &mut Vec<Diagnostic>,
) -> Vaddrs<'s> {
    let system = &fiducia.system;
    let region = |name: &str| {
        names
            .mrs
            .get(name)
            .map(|&id| &system.memory_regions[id.index()])
    };

    // Each PD's channel buffers, in channel order, so allocation is
    // deterministic.
    let mut pd_buffers: HashMap<&str, Vec<(&ChannelDecl, &MemoryRegionDecl)>> = HashMap::new();
    for ch in &system.channels {
        let Some(mr) = ch.buffer.as_ref().and_then(|b| region(&b.region)) else {
            continue;
        };
        pd_buffers
            .entry(ch.sender.as_str())
            .or_default()
            .push((ch, mr));
        // A self-loop lists the same PD twice; map its buffer once.
        if ch.receiver != ch.sender {
            pd_buffers
                .entry(ch.receiver.as_str())
                .or_default()
                .push((ch, mr));
        }
    }

    let mut vaddrs = Vaddrs::default();
    let mut seen = Vec::new();
    for (index, pd) in system.protection_domains.iter().enumerate() {
        let pd_name = pd.name.as_str();
        if seen.contains(&pd_name) {
            continue;
        }
        seen.push(pd_name);
        let program = fiducia
            .programs
            .iter()
            .find(|p| p.pd_name == pd_name)
            .map(|p| &p.program);
        let buffers = pd_buffers.get(pd_name).map_or(&[] as &[_], Vec::as_slice);
        if program.is_none() && buffers.is_empty() {
            continue;
        }
        let pd = Pd {
            id: PdId::new(index),
            name: pd_name,
            program,
            buffers,
        };
        layout_pd(&pd, &system.filename, &region, &mut vaddrs, errors);
    }
    vaddrs
}

/// One protection domain's share of the layout: its program, if it has
/// one, and the buffers of the channels it ends.
struct Pd<'s, 'a> {
    id: PdId,
    name: &'s str,
    /// `None` for a PD without a `.fi`, which can still end a buffered
    /// channel.
    program: Option<&'s Program>,
    buffers: &'a [(&'s ChannelDecl, &'s MemoryRegionDecl)],
}

/// One PD's vaddrs: check the pinned ones' alignment, allocate the rest and
/// the PD's channel buffers, and detect overlapping mappings.
fn layout_pd<'s>(
    pd: &Pd<'s, '_>,
    fis_filename: &str,
    region: &dyn Fn(&str) -> Option<&'s MemoryRegionDecl>,
    vaddrs: &mut Vaddrs<'s>,
    errors: &mut Vec<Diagnostic>,
) {
    let program = pd.program;
    let mappings = program.map_or(&[] as &[_], |p| p.mappings.as_slice());

    let mut needs_allocation = !pd.buffers.is_empty();
    for mapping in mappings {
        let Some(mr) = region(&mapping.mem_region) else {
            continue;
        };
        if let Some(vaddr) = mapping.vaddr {
            if !vaddr.is_aligned(mr.page_size) {
                errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': vaddr {} is not aligned to page size {}",
                        mapping.name, pd.name, vaddr, mr.page_size
                    ),
                    mapping.vaddr_offset..mapping.vaddr_offset + format!("{vaddr}").len(),
                    program.expect("mapping implies program").filename.clone(),
                ));
            }
            vaddrs
                .mappings
                .insert((pd.id, mapping.name.as_str()), vaddr.value());
        } else {
            needs_allocation = true;
        }
    }

    if needs_allocation {
        let mut allocator = VAddrAllocator::new(
            VAddrAllocator::DEFAULT_BASE,
            VAddrAllocator::DEFAULT_USER_TOP,
            VAddrAllocator::DEFAULT_STACK_SIZE,
        );
        for mapping in mappings {
            if let (Some(vaddr), Some(mr)) = (mapping.vaddr, region(&mapping.mem_region)) {
                allocator.register(vaddr.value(), mr.size.value());
            }
        }
        for mapping in mappings {
            if mapping.vaddr.is_some() {
                continue;
            }
            let Some(mr) = region(&mapping.mem_region) else {
                continue;
            };
            match allocator.allocate(mr.size.value(), mr.page_size.value()) {
                Some(addr) => {
                    vaddrs.mappings.insert((pd.id, mapping.name.as_str()), addr);
                }
                None => errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': failed to allocate vaddr (out of address space)",
                        mapping.name, pd.name
                    ),
                    mapping.span.clone(),
                    program.expect("mapping implies program").filename.clone(),
                )),
            }
        }
        // Buffers after the mappings, so they never collide with them.
        // Errors point at the channel in the `.fis`: there is no mapping.
        for (ch, mr) in pd.buffers {
            match allocator.allocate(mr.size.value(), mr.page_size.value()) {
                Some(addr) => {
                    vaddrs.buffers.insert((pd.id, mr.name.as_str()), addr);
                }
                None => errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': failed to allocate vaddr for buffer region '{}' in PD '{}' (out of address space)",
                        ch.name, mr.name, pd.name
                    ),
                    ch.span.clone(),
                    fis_filename.to_owned(),
                )),
            }
        }
    }

    let Some(program) = program else { return };
    let mut ranges: Vec<(u64, u64, &str, Range<usize>)> = Vec::new();
    for mapping in &program.mappings {
        let addr = vaddrs.mappings.get(&(pd.id, mapping.name.as_str()));
        if let (Some(&addr), Some(mr)) = (addr, region(&mapping.mem_region)) {
            ranges.push((
                addr,
                addr + mr.size.value(),
                mapping.name.as_str(),
                mapping.span.clone(),
            ));
        }
    }
    check_overlaps(pd.name, program, &ranges, errors);
}

/// Report an error for each mapping whose vaddr range overlaps an earlier one.
fn check_overlaps(
    pd_name: &str,
    program: &Program,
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
                    program.filename.clone(),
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
