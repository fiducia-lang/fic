//! Address and channel-id allocation.
//!
//! Home of the bump allocators for virtual addresses (per-PD) and channel ids
//! (respecting the seL4 Microkit limits: max 62 channels per PD, page-aligned
//! addresses, stack reservation), and of the channel-id allocation **pass**.
//!
//! The pass ([`allocate_channel_ids`]) runs **last** in the front-end — after
//! [`resolve`](super::resolve), [`validate`](super::validate) and
//! [`typecheck`](super::typecheck) — so ids are only handed out for a clean
//! AST. It writes ids onto the AST endpoints, completing the AST: after it
//! runs, everything is decided except physical addresses (chosen by
//! `microkit_tool`) and the optional declared IRQ id.
//!
//! All consumers read the allocated ids off the AST rather than re-deriving
//! them, so they can never disagree: [`codegen::lower`](crate::codegen::lower)
//! (SDF/image), [`emit::sdf::lower`](crate::emit::sdf) (SDF IR/XML) and the C
//! emitter ([`emit::c`](crate::emit::c)).

use std::collections::{HashMap, HashSet};

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::System;

/// A contiguous virtual address range `[start, end)`.
#[derive(Debug, Clone)]
pub struct VAddrRange {
    start: u64,
    end: u64, // Exclusive
}

impl VAddrRange {
    /// Create a new range from `start` (inclusive) to `end` (exclusive).
    pub fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    /// Exclusive end of the range.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// Size of the range in bytes.
    pub fn size(&self) -> u64 {
        self.end - self.start
    }

    /// Check if this range overlaps with another.
    pub fn overlaps(&self, other: &VAddrRange) -> bool {
        !(self.end <= other.start || other.end <= self.start)
    }
}

/// Bump allocator for virtual addresses within a single protection domain.
///
/// Allocates aligned, non-overlapping ranges between `base_addr` and
/// `user_top - stack_size`.
#[derive(Debug, Clone)]
pub struct VAddrAllocator {
    base_addr: u64,
    max_addr: u64,
    current_addr: u64,
    allocated_ranges: Vec<VAddrRange>,
}

impl VAddrAllocator {
    /// Default base address for PD address spaces (3 MiB).
    pub const DEFAULT_BASE: u64 = 0x4000_0000;
    /// `AArch64` user address space limit (128 TB).
    pub const DEFAULT_USER_TOP: u64 = 0x8000_0000_0000;
    /// Default stack reservation (16 KiB).
    pub const DEFAULT_STACK_SIZE: u64 = 0x4000;

    /// Create a new allocator for the given address space bounds.
    pub fn new(base_addr: u64, user_top: u64, stack_size: u64) -> Self {
        Self {
            base_addr,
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
    pub fn allocate(&mut self, size: u64, alignment: u64) -> Option<u64> {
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

    /// Reset allocator to initial state.
    pub fn reset(&mut self) {
        self.current_addr = self.base_addr;
        self.allocated_ranges.clear();
    }

    /// Total bytes currently allocated.
    pub fn allocated_size(&self) -> u64 {
        self.allocated_ranges.iter().map(VAddrRange::size).sum()
    }

    /// Register an externally-specified range as occupied (for explicit vaddrs).
    pub fn register(&mut self, start: u64, size: u64) {
        self.allocated_ranges
            .push(VAddrRange::new(start, start + size));
    }

    /// Return the list of allocated ranges (for overlap checking).
    pub fn ranges(&self) -> &[VAddrRange] {
        &self.allocated_ranges
    }
}

/// System-wide virtual address allocator managing per-PD allocators.
///
/// Each protection domain gets its own independent address space starting
/// at [`BASE_ADDR`](Self::BASE_ADDR).
#[derive(Debug)]
pub struct SystemVAddrAllocator {
    user_top: u64,
    pd_allocators: HashMap<String, VAddrAllocator>,
}

impl SystemVAddrAllocator {
    /// `AArch64` user address space limit (128 TB).
    pub const USER_TOP_AARCH64: u64 = 0x8000_0000_0000;

    /// Default base address for PD address spaces (3 MiB).
    pub const BASE_ADDR: u64 = 0x0030_0000;

    /// Create a new system allocator for the given architecture.
    pub fn new(_arch: &str) -> Self {
        // Currently only aarch64 is supported
        Self {
            user_top: Self::USER_TOP_AARCH64,
            pd_allocators: HashMap::new(),
        }
    }

    /// Allocate virtual address for a protection domain.
    ///
    /// Creates a per-PD allocator on first use. Subsequent calls for the
    /// same PD continue from where the last allocation left off.
    pub fn allocate_for_pd(
        &mut self,
        pd_name: &str,
        _priority: u32,
        size: u64,
        alignment: u64,
        stack_size: u64,
    ) -> Option<u64> {
        let allocator = self
            .pd_allocators
            .entry(pd_name.to_string())
            .or_insert_with(|| VAddrAllocator::new(Self::BASE_ADDR, self.user_top, stack_size));

        allocator.allocate(size, alignment)
    }

    /// Get allocator for a specific PD (for inspection).
    pub fn get_allocator(&self, pd_name: &str) -> Option<&VAddrAllocator> {
        self.pd_allocators.get(pd_name)
    }
}

/// Per-PD channel ID allocator (ids `0..=MAX_CHANNEL_ID`, seL4 Microkit's
/// per-PD limit). Tracks the set of ids in use per PD and hands out the lowest
/// free one.
///
/// ```
/// use fic::ChannelIdAllocator;
///
/// let mut alloc = ChannelIdAllocator::new();
/// assert_eq!(alloc.allocate_for_pd("pd1"), Some(0));
/// assert_eq!(alloc.allocate_for_pd("pd1"), Some(1));
/// assert_eq!(alloc.allocate_for_pd("pd2"), Some(0)); // independent
/// ```
#[derive(Debug, Default)]
pub struct ChannelIdAllocator {
    /// Ids already allocated per PD.
    used: HashMap<String, HashSet<u32>>,
}

impl ChannelIdAllocator {
    /// Maximum channel ID (seL4 Microkit limitation).
    pub const MAX_CHANNEL_ID: u32 = 62;

    /// Create a new channel ID allocator.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate the lowest free channel ID for a protection domain.
    ///
    /// Returns `None` if the PD has no free id `<= MAX_CHANNEL_ID` left.
    pub fn allocate_for_pd(&mut self, pd_name: &str) -> Option<u32> {
        let used = self.used.entry(pd_name.to_string()).or_default();
        let id = (0..=Self::MAX_CHANNEL_ID).find(|id| !used.contains(id))?;
        used.insert(id);
        Some(id)
    }

    /// Number of ids allocated for a PD.
    pub fn get_count(&self, pd_name: &str) -> usize {
        self.used.get(pd_name).map_or(0, HashSet::len)
    }

    /// Reset all allocations.
    pub fn reset(&mut self) {
        self.used.clear();
    }
}

/// Allocate per-PD channel ids, writing them onto each channel's `sender`/
/// `receiver` [`Endpoint::id`](crate::parser::Endpoint).
///
/// Traversal order fixes the numbering and must stay stable, since ids are
/// baked into generated artifacts: channel endpoint ids in `channels` order,
/// sender then receiver, each PD drawing from one shared [`ChannelIdAllocator`].
///
/// IRQ ids are **not** allocated here — a PD's IRQ channel id is `pd.irq`
/// (the hardware number), applied directly by the emit stages.
///
/// # Errors
///
/// Returns diagnostics if a PD needs more channel ids than the `0..=62` space
/// allows.
pub fn allocate_channel_ids(system: &mut System) -> Result<(), Diagnostics> {
    let mut allocator = ChannelIdAllocator::new();
    let mut errors = Vec::new();
    let max = ChannelIdAllocator::MAX_CHANNEL_ID;

    // Number each channel endpoint from its PD's free ids.
    for ch in &mut system.channels {
        for end in [&mut ch.sender, &mut ch.receiver] {
            match allocator.allocate_for_pd(&end.pd) {
                Some(id) => end.id = Some(id),
                None => errors.push(Diagnostic::at(
                    format!(
                        "protection domain '{}': too many channels — only {} ids \
                         (0..={max}) are available per PD",
                        end.pd,
                        max + 1
                    ),
                    end.offset..end.offset + end.pd.len(),
                    system.filename.clone(),
                )),
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    // --- Virtual address allocation ---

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

        let vaddr1 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr1, Some(0x200000));

        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x201000));

        assert_eq!(allocator.allocated_size(), 0x2000);
    }

    #[test]
    fn test_vaddr_allocator_alignment() {
        let mut allocator = VAddrAllocator::new(0x200000, 0x80000000, 4096);

        let vaddr = allocator.allocate(0x200000, 0x200000);
        assert_eq!(vaddr, Some(0x200000)); // Already aligned

        let vaddr2 = allocator.allocate(0x1000, 0x1000);
        assert_eq!(vaddr2, Some(0x400000));
    }

    #[test]
    fn test_vaddr_allocator_overflow() {
        let mut allocator = VAddrAllocator::new(0x200000, 0x300000, 4096); // Only ~1MB space
        let vaddr = allocator.allocate(0x200000, 0x1000);
        assert_eq!(vaddr, None);
    }

    #[test]
    fn test_system_vaddr_allocator() {
        let mut system_allocator = SystemVAddrAllocator::new("aarch64");

        let vaddr1 = system_allocator.allocate_for_pd("pd1", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr1, Some(0x300000));

        let vaddr2 = system_allocator.allocate_for_pd("pd1", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr2, Some(0x301000));

        // Different PD starts from base again.
        let vaddr3 = system_allocator.allocate_for_pd("pd2", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr3, Some(0x300000));
    }

    // --- Channel-id allocator primitive ---

    #[test]
    fn test_channel_id_allocator() {
        let mut allocator = ChannelIdAllocator::new();

        assert_eq!(allocator.allocate_for_pd("pd1"), Some(0));
        assert_eq!(allocator.allocate_for_pd("pd1"), Some(1));
        assert_eq!(allocator.allocate_for_pd("pd1"), Some(2));
        assert_eq!(allocator.allocate_for_pd("pd2"), Some(0));

        assert_eq!(allocator.get_count("pd1"), 3);
        assert_eq!(allocator.get_count("pd2"), 1);
    }

    #[test]
    fn test_channel_id_allocator_max() {
        let mut allocator = ChannelIdAllocator::new();
        for i in 0..=ChannelIdAllocator::MAX_CHANNEL_ID {
            assert_eq!(allocator.allocate_for_pd("pd1"), Some(i));
        }
        assert_eq!(allocator.allocate_for_pd("pd1"), None);
    }

    // --- The allocation pass ---

    fn allocated(src: &str) -> System {
        let mut system = parse_system(src).unwrap();
        allocate_channel_ids(&mut system).unwrap();
        system
    }

    #[test]
    fn numbers_channel_endpoints_per_pd() {
        let system = allocated(
            "ProtectionDomain pd1(100);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;\n\
             Chan ch2 = pd1 <-> pd2;",
        );
        let ch1 = &system.channels[0];
        let ch2 = &system.channels[1];

        // Each PD numbers its own endpoints from 0.
        assert_eq!(ch1.sender.pd, "pd1");
        assert_eq!(ch1.sender.id, Some(0));
        assert_eq!(ch1.receiver.pd, "pd2");
        assert_eq!(ch1.receiver.id, Some(0));
        assert_eq!(ch2.sender.id, Some(1)); // pd1's second channel
        assert_eq!(ch2.receiver.id, Some(1)); // pd2's second channel
    }

    #[test]
    fn irq_does_not_consume_a_channel_id() {
        // A PD's hardware IRQ has no bearing on channel-id allocation (its
        // channel id is `pd.irq`, applied at emit time, not allocated here).
        let system = allocated(
            "ProtectionDomain pd1(100, 32);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        );
        assert_eq!(system.channels[0].sender.id, Some(0));
    }

    #[test]
    fn is_deterministic() {
        let src = "ProtectionDomain pd1(100);\n\
                   ProtectionDomain pd2(200);\n\
                   Chan ch1 = pd1 <-> pd2;";
        let first = allocated(src);
        let second = allocated(src);
        assert_eq!(first.channels[0].sender.id, second.channels[0].sender.id);
        assert_eq!(
            first.channels[0].receiver.id,
            second.channels[0].receiver.id
        );
    }
}
