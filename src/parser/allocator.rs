//! Address and channel ID allocation for protection domains.
//!
//! Provides bump allocators for virtual addresses (per-PD) and channel IDs,
//! respecting seL4 Microkit constraints (max 62 channels per PD, page-aligned
//! addresses, stack reservation).

use std::collections::HashMap;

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

/// Per-PD channel ID allocator (max 62 channels per PD).
///
/// ```
/// use fic::ChannelIdAllocator;
///
/// let mut alloc = ChannelIdAllocator::new();
/// assert_eq!(alloc.allocate_for_pd("pd1"), Some(0));
/// assert_eq!(alloc.allocate_for_pd("pd1"), Some(1));
/// assert_eq!(alloc.allocate_for_pd("pd2"), Some(0)); // independent
/// ```
#[derive(Debug)]
pub struct ChannelIdAllocator {
    pd_channel_ids: HashMap<String, u32>,
}

impl ChannelIdAllocator {
    /// Maximum channel ID (seL4 Microkit limitation).
    pub const MAX_CHANNEL_ID: u32 = 62;

    /// Create a new channel ID allocator.
    pub fn new() -> Self {
        Self {
            pd_channel_ids: HashMap::new(),
        }
    }

    /// Allocate the next channel ID for a protection domain.
    ///
    /// Returns `None` if the PD has exceeded [`MAX_CHANNEL_ID`](Self::MAX_CHANNEL_ID).
    pub fn allocate_for_pd(&mut self, pd_name: &str) -> Option<u32> {
        let next_id: &mut u32 = self.pd_channel_ids.entry(pd_name.to_string()).or_insert(0);

        if *next_id > Self::MAX_CHANNEL_ID {
            return None;
        }

        let channel_id = *next_id;
        *next_id += 1;

        Some(channel_id)
    }

    /// Current channel count for a PD.
    pub fn get_count(&self, pd_name: &str) -> u32 {
        self.pd_channel_ids.get(pd_name).copied().unwrap_or(0)
    }

    /// Reset all allocations.
    pub fn reset(&mut self) {
        self.pd_channel_ids.clear();
    }
}

impl Default for ChannelIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-PD channel/IRQ ids, computed once from a [`System`](crate::parser::ast::System)
/// so [`codegen::lower`](crate::codegen::lower) and the C emitter
/// ([`emit::c`](crate::emit::c)) always agree on numbering without either
/// threading state to the other.
#[derive(Debug, Default, Clone)]
pub struct ChannelIds {
    irq: HashMap<String, u32>,
    channel: HashMap<(String, String), u32>,
}

impl ChannelIds {
    /// The IRQ channel id for `pd_name`, if it has an IRQ.
    pub fn irq_id(&self, pd_name: &str) -> Option<u32> {
        self.irq.get(pd_name).copied()
    }

    /// The channel id `pd_name` uses for `channel_name`.
    pub fn channel_id(&self, pd_name: &str, channel_name: &str) -> Option<u32> {
        self.channel
            .get(&(pd_name.to_string(), channel_name.to_string()))
            .copied()
    }
}

/// Compute ids for every PD/channel in `system`, in the same order
/// [`codegen::lower`](crate::codegen::lower) walks them: IRQ ids first (one
/// per PD with `irq` set, in `protection_domains` order), then channel ids
/// (sender then receiver, in `channels` order). Both draw from a single
/// shared [`ChannelIdAllocator`], so callers that only have a `System` (no
/// `SystemDescription`) can still derive the exact ids `codegen::lower`
/// will assign.
pub fn compute_channel_ids(system: &crate::parser::ast::System) -> ChannelIds {
    let mut allocator = ChannelIdAllocator::new();
    let mut ids = ChannelIds::default();

    for pd in &system.protection_domains {
        if pd.irq.is_some() {
            if let Some(id) = allocator.allocate_for_pd(&pd.name) {
                ids.irq.insert(pd.name.clone(), id);
            }
        }
    }
    for ch in &system.channels {
        if let Some(id) = allocator.allocate_for_pd(&ch.sender) {
            ids.channel.insert((ch.sender.clone(), ch.name.clone()), id);
        }
        if let Some(id) = allocator.allocate_for_pd(&ch.receiver) {
            ids.channel
                .insert((ch.receiver.clone(), ch.name.clone()), id);
        }
    }

    ids
}

#[cfg(test)]
mod tests {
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

        assert_eq!(allocator.allocated_size(), 0x2000);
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
    fn test_system_vaddr_allocator() {
        let mut system_allocator = SystemVAddrAllocator::new("aarch64");

        // Allocate for PD "pd1"
        let vaddr1 = system_allocator.allocate_for_pd("pd1", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr1, Some(0x300000));

        // Allocate more for same PD
        let vaddr2 = system_allocator.allocate_for_pd("pd1", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr2, Some(0x301000));

        // Allocate for different PD (should start from base again)
        let vaddr3 = system_allocator.allocate_for_pd("pd2", 100, 0x1000, 0x1000, 4096);
        assert_eq!(vaddr3, Some(0x300000));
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

        assert_eq!(allocator.get_count("pd1"), 3);
        assert_eq!(allocator.get_count("pd2"), 1);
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

    #[test]
    fn test_compute_channel_ids_matches_allocation_order() {
        // pd1 has an IRQ, so its IRQ id (0) is allocated before either
        // channel endpoint id — mirroring `codegen::lower`'s PD-then-channel
        // walk order.
        let system = crate::parser::parse_system(
            "ProtectionDomain pd1(100, 32);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        let ids = compute_channel_ids(&system);

        assert_eq!(ids.irq_id("pd1"), Some(0));
        assert_eq!(ids.channel_id("pd1", "ch1"), Some(1));
        assert_eq!(ids.channel_id("pd2", "ch1"), Some(0));
        assert_eq!(ids.irq_id("pd2"), None);
        assert_eq!(ids.channel_id("pd1", "nonexistent"), None);
    }

    #[test]
    fn test_compute_channel_ids_deterministic() {
        let system = crate::parser::parse_system(
            "ProtectionDomain pd1(100, 32);\n\
             ProtectionDomain pd2(200);\n\
             Chan ch1 = pd1 <-> pd2;",
        )
        .unwrap();
        let first = compute_channel_ids(&system);
        let second = compute_channel_ids(&system);

        assert_eq!(first.irq_id("pd1"), second.irq_id("pd1"));
        assert_eq!(
            first.channel_id("pd1", "ch1"),
            second.channel_id("pd1", "ch1")
        );
        assert_eq!(
            first.channel_id("pd2", "ch1"),
            second.channel_id("pd2", "ch1")
        );
    }
}
