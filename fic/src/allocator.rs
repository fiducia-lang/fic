//! Address and channel ID allocation for protection domains

use std::collections::HashMap;

/// Virtual address range
#[derive(Debug, Clone)]
pub struct VAddrRange {
    start: u64,
    end: u64, // Exclusive
}

impl VAddrRange {
    pub fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    pub fn size(&self) -> u64 {
        self.end - self.start
    }

    /// Check if this range overlaps with another
    pub fn overlaps(&self, other: &VAddrRange) -> bool {
        !(self.end <= other.start || other.end <= self.start)
    }
}

/// Virtual address allocator for a single protection domain
#[derive(Debug, Clone)]
pub struct VAddrAllocator {
    base_addr: u64,
    user_top: u64,
    stack_size: u64,
    max_addr: u64,
    current_addr: u64,
    allocated_ranges: Vec<VAddrRange>,
}

impl VAddrAllocator {
    pub fn new(base_addr: u64, user_top: u64, stack_size: u64) -> Self {
        let max_addr = user_top - stack_size;

        Self {
            base_addr,
            user_top,
            stack_size,
            max_addr,
            current_addr: base_addr,
            allocated_ranges: Vec::new(),
        }
    }

    /// Allocate a virtual address range
    ///
    /// # Arguments
    /// * `size` - Size in bytes to allocate
    /// * `alignment` - Required alignment (must be power of 2)
    ///
    /// # Returns
    /// Some(vaddr) if allocation succeeds, None otherwise
    pub fn allocate(&mut self, size: u64, alignment: u64) -> Option<u64> {
        // Align current address
        if self.current_addr % alignment != 0 {
            self.current_addr = ((self.current_addr / alignment) + 1) * alignment;
        }

        // Check if we have space
        if self.current_addr + size > self.max_addr {
            return None;
        }

        let vaddr = self.current_addr;
        let new_range = VAddrRange::new(vaddr, vaddr + size);

        // Verify no overlap with existing allocations
        for existing_range in &self.allocated_ranges {
            if new_range.overlaps(existing_range) {
                return None;
            }
        }

        // Record allocation
        self.allocated_ranges.push(new_range);
        self.current_addr = vaddr + size;

        Some(vaddr)
    }

    /// Reset allocator to initial state
    pub fn reset(&mut self) {
        self.current_addr = self.base_addr;
        self.allocated_ranges.clear();
    }

    /// Get current allocated size
    pub fn allocated_size(&self) -> u64 {
        self.allocated_ranges.iter().map(|r| r.size()).sum()
    }
}

/// System-wide virtual address allocator (manages per-PD allocators)
#[derive(Debug)]
pub struct SystemVAddrAllocator {
    user_top: u64,
    pd_allocators: HashMap<String, VAddrAllocator>,
}

impl SystemVAddrAllocator {
    /// AArch64 user address space limit (128 TB)
    pub const USER_TOP_AARCH64: u64 = 0x800000000000;

    /// Default base address for PD address spaces
    pub const BASE_ADDR: u64 = 0x300000; // 3MB

    pub fn new(arch: &str) -> Self {
        let user_top = match arch {
            "aarch64" => Self::USER_TOP_AARCH64,
            _ => Self::USER_TOP_AARCH64, // Default to aarch64
        };

        Self {
            user_top,
            pd_allocators: HashMap::new(),
        }
    }

    /// Allocate virtual address for a protection domain
    ///
    /// # Arguments
    /// * `pd_name` - Protection domain name
    /// * `priority` - PD priority (unused for now, could affect base address)
    /// * `size` - Size to allocate
    /// * `alignment` - Required alignment
    /// * `stack_size` - Stack size for this PD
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

    /// Get allocator for a specific PD (for inspection)
    pub fn get_allocator(&self, pd_name: &str) -> Option<&VAddrAllocator> {
        self.pd_allocators.get(pd_name)
    }
}

/// Channel ID allocator (per-PD, max 62 channels)
#[derive(Debug)]
pub struct ChannelIdAllocator {
    pd_channel_ids: HashMap<String, u32>,
}

impl ChannelIdAllocator {
    /// Maximum channel ID (seL4 Microkit limitation)
    pub const MAX_CHANNEL_ID: u32 = 62;

    pub fn new() -> Self {
        Self {
            pd_channel_ids: HashMap::new(),
        }
    }

    /// Allocate a channel ID for a protection domain
    ///
    /// # Arguments
    /// * `pd_name` - Protection domain name
    ///
    /// # Returns
    /// Some(channel_id) if successful, None if PD has exceeded max channels
    pub fn allocate_for_pd(&mut self, pd_name: &str) -> Option<u32> {
        let next_id = self.pd_channel_ids.entry(pd_name.to_string()).or_insert(0);

        if *next_id > Self::MAX_CHANNEL_ID {
            return None;
        }

        let channel_id = *next_id;
        *next_id += 1;

        Some(channel_id)
    }

    /// Get current channel count for a PD
    pub fn get_count(&self, pd_name: &str) -> u32 {
        self.pd_channel_ids.get(pd_name).copied().unwrap_or(0)
    }

    /// Reset allocator
    pub fn reset(&mut self) {
        self.pd_channel_ids.clear();
    }
}

impl Default for ChannelIdAllocator {
    fn default() -> Self {
        Self::new()
    }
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
}
