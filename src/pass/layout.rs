//! Lowering-time id and address allocation.
//!
//! Channel/IRQ ids and mapping virtual addresses are *derived* — an SDF
//! artifact, not part of the `CoreFi` program a user wrote — so they are
//! never stored on the AST. [`Layout::compute`] resolves them once, after
//! name resolution (`pass::resolve`) and before typechecking, so exhaustion
//! (too many channels/IRQs on a PD, out-of-vaddr-space, overlapping
//! mappings) is reported as an ordinary diagnostic rather than surfacing
//! late inside a backend's lowering pass. `lower::fis2sdf`, `emit::sdf`, and
//! `emit::dot` all consume the resulting [`Layout`] instead of each
//! re-deriving ids/vaddrs independently.
//!
//! Also replaces `SystemTopology` (#151): its declaration-order PD/channel
//! collection is folded in here as [`Layout::pd_names`]/[`Layout::pd_index`]/
//! [`Layout::channels`], since every caller of that structural data already
//! runs after a successful [`Layout::compute`] in practice.

use std::collections::HashMap;
use std::ops::Range;

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::{ChannelDecl, Fiducia, MemoryRegionDecl, Program};

/// What is bound to a given local channel/notification id within a PD.
#[derive(Debug, Clone, Copy)]
pub enum Endpoint<'s> {
    /// One end of a channel.
    Channel {
        /// The channel declaration.
        decl: &'s ChannelDecl,
        /// Whether this PD is the channel's sender (`false` = receiver).
        is_sender: bool,
    },
    /// The PD's IRQ notification slot.
    Irq,
}

/// Resolved channel/IRQ ids and mapping vaddrs for a [`Fiducia`], plus the
/// declaration-order PD/channel listing `SystemTopology` used to provide.
///
/// Borrows from the `Fiducia` it was computed from, so it cannot be
/// returned alongside a `Fiducia` from the same function (that's a
/// self-referential-struct pattern Rust rejects) — compute it in the same
/// scope right after obtaining the `Fiducia`:
///
/// ```ignore
/// let (fiducia, data_env) = ast(input)?;
/// let layout = Layout::compute(&fiducia)?;
/// ```
pub struct Layout<'s> {
    /// PD names in declaration order, deduplicated.
    pub pd_names: Vec<&'s str>,
    /// PD name -> position in `pd_names`.
    pub pd_index: HashMap<&'s str, usize>,
    /// Channel declarations, in declaration order.
    pub channels: Vec<&'s ChannelDecl>,
    /// Parallel to `channels`: `(sender id, receiver id)`.
    pub channel_ids: Vec<(u32, u32)>,
    /// PD name -> IRQ notification slot, for PDs with `irq: Some`.
    pub irq_ids: HashMap<&'s str, u32>,
    /// `(pd name, mapping name)` -> resolved virtual address.
    pub mapping_vaddrs: HashMap<(&'s str, &'s str), u64>,
    /// `(pd name, local id)` -> what's bound to that id, for reverse lookup.
    pub pd_channel_table: HashMap<(&'s str, u32), Endpoint<'s>>,
}

impl<'s> Layout<'s> {
    /// Resolve channel/IRQ ids and mapping vaddrs for `fiducia`.
    ///
    /// Assumes `fiducia` has already passed name resolution (undeclared
    /// references are `resolve`'s responsibility, not this pass's) — a
    /// mapping whose memory region isn't found is silently skipped here
    /// rather than re-reported.
    pub fn compute(fiducia: &'s Fiducia) -> Result<Self, Diagnostics> {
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

        let mut id_alloc = ChannelIdAllocator::new();
        let mut irq_ids = HashMap::new();
        let mut pd_channel_table = HashMap::new();

        // IRQ notification slots and channel endpoint ids share one id space
        // per PD (both are just "slot N in this PD's notification table"),
        // so they must be allocated from the same counter, in declaration
        // order, to guarantee they never collide.
        for pd in &fiducia.system.protection_domains {
            if pd.irq.is_some() {
                match id_alloc.allocate_for_pd(&pd.name) {
                    Some(id) => {
                        irq_ids.insert(pd.name.as_str(), id);
                        pd_channel_table.insert((pd.name.as_str(), id), Endpoint::Irq);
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

        let mut channel_ids = Vec::with_capacity(channels.len());
        for ch in &channels {
            let id_a = id_alloc.allocate_for_pd(&ch.sender);
            let id_b = id_alloc.allocate_for_pd(&ch.receiver);
            match (id_a, id_b) {
                (Some(a), Some(b)) => {
                    channel_ids.push((a, b));
                    pd_channel_table.insert(
                        (ch.sender.as_str(), a),
                        Endpoint::Channel {
                            decl: ch,
                            is_sender: true,
                        },
                    );
                    pd_channel_table.insert(
                        (ch.receiver.as_str(), b),
                        Endpoint::Channel {
                            decl: ch,
                            is_sender: false,
                        },
                    );
                }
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

        let mr_names: HashMap<&str, &MemoryRegionDecl> = fiducia
            .system
            .memory_regions
            .iter()
            .map(|mr| (mr.name.as_str(), mr))
            .collect();

        let mut mapping_vaddrs = HashMap::new();
        for pd in &fiducia.programs {
            resolve_mapping_vaddrs(
                pd.pd_name.as_str(),
                &pd.program,
                &mr_names,
                &mut mapping_vaddrs,
                &mut errors,
            );
        }

        if errors.is_empty() {
            Ok(Self {
                pd_names,
                pd_index,
                channels,
                channel_ids,
                irq_ids,
                mapping_vaddrs,
                pd_channel_table,
            })
        } else {
            let mut diags = Diagnostics(errors);
            diags.resolve_sources();
            Err(diags)
        }
    }
}

/// Resolve vaddrs for one PD's mappings: check alignment of explicit
/// vaddrs, allocate missing ones, and detect overlaps. Writes results into
/// `mapping_vaddrs` rather than mutating the AST.
fn resolve_mapping_vaddrs<'s>(
    pd_name: &'s str,
    program: &'s Program,
    mr_names: &HashMap<&'s str, &'s MemoryRegionDecl>,
    mapping_vaddrs: &mut HashMap<(&'s str, &'s str), u64>,
    errors: &mut Vec<Diagnostic>,
) {
    let mut needs_allocation = false;
    for mapping in &program.mappings {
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
                    program.filename.clone(),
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

        for mapping in &program.mappings {
            if let Some(vaddr) = mapping.vaddr {
                if let Some(mr) = mr_names.get(mapping.mem_region.as_str()) {
                    allocator.register(vaddr.value(), mr.size.value());
                }
            }
        }

        for mapping in &program.mappings {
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
                    program.filename.clone(),
                )),
            }
        }
    }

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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};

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
        let layout = Layout::compute(&f).unwrap();

        assert_eq!(layout.pd_names, vec!["b", "a"]);
        assert_eq!(layout.pd_index.get("b"), Some(&0));
        assert_eq!(layout.pd_index.get("a"), Some(&1));
        assert_eq!(layout.channels.len(), 1);
        assert_eq!(layout.channels[0].name, "ch1");
    }

    #[test]
    fn empty_system_has_no_pds_or_channels() {
        let f = fiducia("", vec![]);
        let layout = Layout::compute(&f).unwrap();

        assert!(layout.pd_names.is_empty());
        assert!(layout.pd_index.is_empty());
        assert!(layout.channels.is_empty());
    }

    #[test]
    fn allocates_channel_ids_independently_per_pd() {
        let f = fiducia(
            "ProtectionDomain a(10); ProtectionDomain b(20); ProtectionDomain c(30);
             Chan ab = a <-> b; Chan ac = a <-> c;",
            vec![],
        );
        let layout = Layout::compute(&f).unwrap();

        assert_eq!(layout.channel_ids, vec![(0, 0), (1, 0)]);
    }

    #[test]
    fn irq_and_channel_ids_share_one_id_space_per_pd() {
        let f = fiducia(
            "ProtectionDomain a(10, 0); ProtectionDomain b(20);
             Chan ab = a <-> b;",
            vec![],
        );
        let layout = Layout::compute(&f).unwrap();

        assert_eq!(layout.irq_ids.get("a"), Some(&0));
        assert_eq!(layout.channel_ids, vec![(1, 0)]);
    }

    #[test]
    fn too_many_channels_on_one_pd_is_an_error() {
        use std::fmt::Write as _;

        let mut src = String::from("ProtectionDomain a(10);\n");
        for i in 0..=63 {
            let _ = writeln!(src, "ProtectionDomain b{i}(20);");
            let _ = writeln!(src, "Chan ch{i} = a <-> b{i};");
        }
        let f = fiducia(&src, vec![]);
        assert!(Layout::compute(&f).is_err());
    }

    #[test]
    fn allocates_missing_vaddrs_without_mutating_ast() {
        let f = fiducia(
            "MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x2000);\nProtectionDomain pd1(100);",
            vec![("pd1", "Mapping m1(mr1, \"rw\");\nMapping m2(mr2, \"rw\");")],
        );
        let layout = Layout::compute(&f).unwrap();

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
        let layout = Layout::compute(&f).unwrap();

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
        assert!(Layout::compute(&f).is_err());
    }

    #[test]
    fn rejects_misaligned_explicit_vaddr() {
        let f = fiducia(
            "MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);",
            vec![("pd1", "Mapping m(buf, 0x1001, \"rw\");")],
        );
        assert!(Layout::compute(&f).is_err());
    }
}
