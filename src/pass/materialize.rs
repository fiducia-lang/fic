//! Materialization: mapping virtual address allocation.
//!
//! Mapping vaddrs are *derived* — an SDF artifact, not part of the `CoreFi`
//! program a user wrote — so they are never stored on the AST.
//! [`materialize`] resolves them once, after name resolution
//! (`pass::resolve`) and before typechecking, so exhaustion (out-of-vaddr-
//! space, overlapping mappings) is reported as an ordinary diagnostic
//! rather than surfacing late inside a backend's lowering pass. `emit::sdf`
//! and `emit::dot` both consume the resulting [`VaddrLayout`] instead of
//! each re-deriving vaddrs independently. Channel/IRQ id allocation used to
//! live here too; it moved to `codegen.rs` (#233) since only the SDF/image
//! backends need ids at all — unlike vaddr fitting, a channel's local slot
//! number isn't a property of the abstract system worth checking
//! universally.
//!
//! Also replaces `SystemTopology` (#151): its declaration-order PD/channel
//! collection is folded in here as [`VaddrLayout::pd_names`]/
//! [`VaddrLayout::pd_index`]/[`VaddrLayout::channels`], since every caller
//! of that structural data already runs after a successful [`materialize`]
//! in practice.
//!
//! This module owns every check about a mapping's vaddr — *alignment*,
//! *allocation* (missing vaddrs), and *overlap* — since `materialize` now
//! runs universally for every emit target (#233), the original reason to
//! split alignment out into `pass::resolve` (so it wouldn't be skipped by
//! targets that didn't call this pass) no longer applies. Keeping all
//! three together also means one pass over a PD's mappings reports every
//! vaddr problem at once, instead of stopping at the first `resolve`-time
//! alignment error before a later `materialize`-time overlap is ever seen.

use std::collections::HashMap;
use std::ops::Range;

use crate::ast::{ChannelDecl, Fiducia, MemoryRegionDecl, Program};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::resolve::SymbolTable;

/// Resolved mapping vaddrs for a [`Fiducia`], plus the declaration-order
/// PD/channel listing `SystemTopology` used to provide.
///
/// Borrows from the `Fiducia` it was computed from, so it cannot be
/// returned alongside a `Fiducia` from the same function (that's a
/// self-referential-struct pattern Rust rejects) — compute it in the same
/// scope right after obtaining the `Fiducia`:
///
/// ```ignore
/// let (fiducia, data_env) = ast(input)?;
/// let symtab = resolve(&fiducia.system, &fiducia.programs)?;
/// let layout = materialize(&symtab, &fiducia)?;
/// ```
#[derive(Debug)]
pub struct VaddrLayout<'s> {
    /// PD names in declaration order, deduplicated.
    pub pd_names: Vec<&'s str>,
    /// PD name -> position in `pd_names`.
    pub pd_index: HashMap<&'s str, usize>,
    /// Channel declarations, in declaration order.
    pub channels: Vec<&'s ChannelDecl>,
    /// `(pd name, mapping name)` -> resolved virtual address.
    pub mapping_vaddrs: HashMap<(&'s str, &'s str), u64>,
    /// `(pd name, region name)` -> resolved virtual address for a
    /// channel-buffer region (`via buf`), implicitly mapped into both
    /// endpoint PDs (#239). Keyed by region name — a region backs at most
    /// one channel and cannot also be explicitly mapped (`resolve`
    /// enforces both), so the key cannot collide with a mapping.
    pub buffer_vaddrs: HashMap<(&'s str, &'s str), u64>,
}

/// Resolve mapping vaddrs for `fiducia`, using the memory-region index
/// `symtab` already built.
///
/// Assumes `fiducia` has already passed name resolution (undeclared
/// references are `resolve`'s responsibility, not this pass's) — a
/// mapping whose memory region isn't found is silently skipped here
/// rather than re-reported.
pub fn materialize<'s>(
    symtab: &SymbolTable<'s>,
    fiducia: &'s Fiducia,
) -> Result<VaddrLayout<'s>, Diagnostics> {
    let mut errors = Vec::new();

    let mut pd_index = HashMap::new();
    let mut pd_names = Vec::new();
    for pd in &fiducia.system.protection_domains {
        if !pd_index.contains_key(pd.name.as_str()) {
            pd_index.insert(pd.name.as_str(), pd_names.len());
            pd_names.push(pd.name.as_str());
        }
    }
    let channels: Vec<&ChannelDecl> = fiducia.system.channels.iter().collect();

    // Channel-buffer regions are implicitly mapped into both endpoint PDs
    // (#239): collect each PD's buffers in channel declaration order so
    // allocation is deterministic.
    let mut pd_buffers: HashMap<&str, Vec<(&ChannelDecl, &MemoryRegionDecl)>> = HashMap::new();
    for ch in &fiducia.system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        let Some(mr) = symtab.mrs.get(buffer.region.as_str()) else {
            continue; // undeclared reference — already reported by `resolve`
        };
        pd_buffers
            .entry(ch.sender.as_str())
            .or_default()
            .push((ch, mr));
        // A self-loop channel lists the same PD twice; map its buffer once.
        if ch.receiver != ch.sender {
            pd_buffers
                .entry(ch.receiver.as_str())
                .or_default()
                .push((ch, mr));
        }
    }

    let mut mapping_vaddrs = HashMap::new();
    let mut buffer_vaddrs = HashMap::new();
    for pd_name in &pd_names {
        let program = fiducia
            .programs
            .iter()
            .find(|p| p.pd_name == *pd_name)
            .map(|p| &p.program);
        let buffers = pd_buffers.get(pd_name).map_or(&[] as &[_], Vec::as_slice);
        if program.is_none() && buffers.is_empty() {
            continue;
        }
        resolve_pd_vaddrs(
            pd_name,
            program,
            buffers,
            &fiducia.system.filename,
            &symtab.mrs,
            &mut mapping_vaddrs,
            &mut buffer_vaddrs,
            &mut errors,
        );
    }

    Diagnostics::finish(
        errors,
        VaddrLayout {
            pd_names,
            pd_index,
            channels,
            mapping_vaddrs,
            buffer_vaddrs,
        },
    )
}

/// Resolve vaddrs for one PD: check alignment of explicit mapping vaddrs,
/// allocate missing ones plus the PD's channel-buffer regions, and detect
/// overlaps. Writes results into `mapping_vaddrs`/`buffer_vaddrs` rather
/// than mutating the AST. `program` is `None` for a PD declared in the
/// `.fis` without a `.fi` — it can still be a channel endpoint, so its
/// buffer regions are allocated regardless.
#[allow(clippy::too_many_arguments)]
fn resolve_pd_vaddrs<'s>(
    pd_name: &'s str,
    program: Option<&'s Program>,
    buffers: &[(&'s ChannelDecl, &'s MemoryRegionDecl)],
    fis_filename: &str,
    mr_names: &HashMap<&'s str, &'s MemoryRegionDecl>,
    mapping_vaddrs: &mut HashMap<(&'s str, &'s str), u64>,
    buffer_vaddrs: &mut HashMap<(&'s str, &'s str), u64>,
    errors: &mut Vec<Diagnostic>,
) {
    let mappings = program.map_or(&[] as &[_], |p| p.mappings.as_slice());

    let mut needs_allocation = !buffers.is_empty();
    for mapping in mappings {
        let Some(mr) = mr_names.get(mapping.mem_region.as_str()) else {
            continue; // undeclared reference — already reported by `resolve`
        };

        if let Some(vaddr) = mapping.vaddr {
            if !vaddr.is_aligned(mr.page_size) {
                errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': vaddr {} is not aligned to page size {}",
                        mapping.name, pd_name, vaddr, mr.page_size
                    ),
                    mapping.vaddr_offset..mapping.vaddr_offset + format!("{vaddr}").len(),
                    program.expect("mapping implies program").filename.clone(),
                ));
            }
            mapping_vaddrs.insert((pd_name, mapping.name.as_str()), vaddr.value());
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
            if let Some(vaddr) = mapping.vaddr {
                if let Some(mr) = mr_names.get(mapping.mem_region.as_str()) {
                    allocator.register(vaddr.value(), mr.size.value());
                }
            }
        }

        for mapping in mappings {
            if mapping.vaddr.is_some() {
                continue;
            }
            let Some(mr) = mr_names.get(mapping.mem_region.as_str()) else {
                continue;
            };
            let size = mr.size.value();
            let alignment = mr.page_size.value();
            match allocator.allocate(size, alignment) {
                Some(addr) => {
                    mapping_vaddrs.insert((pd_name, mapping.name.as_str()), addr);
                }
                None => errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': failed to allocate vaddr (out of address space)",
                        mapping.name, pd_name
                    ),
                    mapping.span.clone(),
                    program.expect("mapping implies program").filename.clone(),
                )),
            }
        }

        // Channel-buffer regions, after explicit mappings so allocation
        // never collides with them. Errors point at the channel decl in
        // the `.fis` — there is no mapping to point at.
        for (ch, mr) in buffers {
            match allocator.allocate(mr.size.value(), mr.page_size.value()) {
                Some(addr) => {
                    buffer_vaddrs.insert((pd_name, mr.name.as_str()), addr);
                }
                None => errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': failed to allocate vaddr for buffer region '{}' in PD '{pd_name}' (out of address space)",
                        ch.name, mr.name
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
        if let Some(&addr) = mapping_vaddrs.get(&(pd_name, mapping.name.as_str())) {
            if let Some(mr) = mr_names.get(mapping.mem_region.as_str()) {
                let size = mr.size.value();
                ranges.push((
                    addr,
                    addr + size,
                    mapping.name.as_str(),
                    mapping.span.clone(),
                ));
            }
        }
    }
    check_overlaps(pd_name, program, &ranges, errors);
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
    /// Default base address for PD address spaces (3 MiB).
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
        let mut allocator = VAddrAllocator::new(0x200000, 0x80000000, 4096);

        // Allocate 4KB page
        let vaddr1 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr1, Some(0x200000));

        // Allocate another 4KB page
        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x201000));
    }

    #[test]
    fn test_vaddr_allocator_alignment() {
        let mut allocator = VAddrAllocator::new(0x200000, 0x80000000, 4096);

        // Allocate with 2MB alignment
        let vaddr = allocator.allocate(0x200000, 0x200000);
        assert_eq!(vaddr, Some(0x200000)); // Already aligned

        // Allocate 4KB after 2MB region
        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x400000));
    }

    #[test]
    fn test_vaddr_allocator_overflow() {
        let mut allocator = VAddrAllocator::new(0x200000, 0x300000, 4096); // Only ~1MB space

        // Try to allocate 2MB (should fail)
        let vaddr = allocator.allocate(0x200000, 0x1000);
        assert_eq!(vaddr, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::resolve::resolve;

    fn fiducia(sys_src: &str, programs: Vec<(&str, &str)>) -> Fiducia {
        let mut system = parse_system(sys_src).unwrap();
        system.filename = "test.fis".to_owned();
        let programs = programs
            .into_iter()
            .map(|(pd_name, src)| {
                let mut program = parse_program(src).unwrap();
                program.filename = "test.fi".to_owned();
                PdProgram {
                    pd_name: pd_name.to_owned(),
                    program,
                }
            })
            .collect();
        Fiducia { system, programs }
    }

    #[test]
    fn collects_pds_and_channels_in_declaration_order() {
        let f = fiducia(
            "ProtectionDomain b(10);\n\
             ProtectionDomain a(20);\n\
             Chan ch1 = b <-> a;",
            vec![],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        assert_eq!(layout.pd_names, vec!["b", "a"]);
        assert_eq!(layout.pd_index.get("b"), Some(&0));
        assert_eq!(layout.pd_index.get("a"), Some(&1));
        assert_eq!(layout.channels.len(), 1);
        assert_eq!(layout.channels[0].name, "ch1");
    }

    #[test]
    fn empty_system_has_no_pds_or_channels() {
        let f = fiducia("", vec![]);
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        assert!(layout.pd_names.is_empty());
        assert!(layout.pd_index.is_empty());
        assert!(layout.channels.is_empty());
    }

    #[test]
    fn allocates_missing_vaddrs_without_mutating_ast() {
        let f = fiducia(
            "MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x2000);\nProtectionDomain pd1(100);",
            vec![("pd1", "Mapping m1(mr1, \"rw\");\nMapping m2(mr2, \"rw\");")],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        assert_eq!(
            layout.mapping_vaddrs.get(&("pd1", "m1")),
            Some(&VAddrAllocator::DEFAULT_BASE)
        );
        assert_eq!(
            layout.mapping_vaddrs.get(&("pd1", "m2")),
            Some(&(VAddrAllocator::DEFAULT_BASE + 0x1000))
        );
        // The AST itself is untouched.
        assert!(f.programs[0].program.mappings[0].vaddr.is_none());
    }

    #[test]
    fn skips_explicit_vaddrs_when_allocating() {
        let f = fiducia(
            "MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x1000);\nProtectionDomain pd1(100);",
            vec![(
                "pd1",
                &format!(
                    "Mapping m1(mr1, {:#x}, \"rw\");\nMapping m2(mr2, \"rw\");",
                    VAddrAllocator::DEFAULT_BASE
                ),
            )],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        assert_eq!(
            layout.mapping_vaddrs.get(&("pd1", "m2")),
            Some(&(VAddrAllocator::DEFAULT_BASE + 0x1000))
        );
    }

    #[test]
    fn detects_overlapping_vaddrs() {
        let f = fiducia(
            "MemoryRegion mr1(0x2000);\nMemoryRegion mr2(0x2000);\nProtectionDomain pd1(100);",
            vec![(
                "pd1",
                "Mapping m1(mr1, 0x1000, \"rw\");\nMapping m2(mr2, 0x2000, \"rw\");",
            )],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        assert!(materialize(&symtab, &f).is_err());
    }

    // --- Channel-buffer regions (#239) ---

    #[test]
    fn buffer_region_allocated_in_both_endpoints() {
        let f = fiducia(
            "MemoryRegion ring(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan c = a --> b via ring;",
            vec![],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        // Both endpoints get a vaddr, even without .fi programs.
        assert_eq!(
            layout.buffer_vaddrs.get(&("a", "ring")),
            Some(&VAddrAllocator::DEFAULT_BASE)
        );
        assert_eq!(
            layout.buffer_vaddrs.get(&("b", "ring")),
            Some(&VAddrAllocator::DEFAULT_BASE)
        );
    }

    #[test]
    fn buffer_allocation_avoids_explicit_mappings() {
        let f = fiducia(
            &format!(
                "MemoryRegion ring(0x1000);\n\
                 MemoryRegion scratch(0x1000);\n\
                 ProtectionDomain a(10);\n\
                 ProtectionDomain b(20);\n\
                 Chan c = a --> b via ring;\n\
                 // scratch pinned at the allocator base in a's space\n"
            ),
            vec![(
                "a",
                &format!(
                    "Mapping s(scratch, {:#x}, \"rw\");",
                    VAddrAllocator::DEFAULT_BASE
                ),
            )],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();

        // a's buffer skips past the pinned mapping; b's starts at the base.
        assert_eq!(
            layout.buffer_vaddrs.get(&("a", "ring")),
            Some(&(VAddrAllocator::DEFAULT_BASE + 0x1000))
        );
        assert_eq!(
            layout.buffer_vaddrs.get(&("b", "ring")),
            Some(&VAddrAllocator::DEFAULT_BASE)
        );
    }

    #[test]
    fn unbuffered_channel_allocates_nothing() {
        let f = fiducia(
            "ProtectionDomain a(10);\nProtectionDomain b(20);\nChan c = a --> b;",
            vec![],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let layout = materialize(&symtab, &f).unwrap();
        assert!(layout.buffer_vaddrs.is_empty());
    }

    // --- Explicit vaddr alignment (moved from pass::resolve — #233) ---

    #[test]
    fn rejects_misaligned_explicit_vaddr() {
        let f = fiducia(
            "MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);",
            vec![("pd1", "Mapping m(buf, 0x1001, \"rw\");")],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        let err = materialize(&symtab, &f).unwrap_err();
        assert!(err.0.iter().any(|d| d.to_string().contains("not aligned")));
    }

    #[test]
    fn accepts_aligned_explicit_vaddr() {
        let f = fiducia(
            "MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);",
            vec![("pd1", "Mapping m(buf, 0x1000, \"rw\");")],
        );
        let symtab = resolve(&f.system, &f.programs).unwrap();
        assert!(materialize(&symtab, &f).is_ok());
    }
}
