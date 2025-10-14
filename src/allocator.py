#!/usr/bin/env python3
"""
Virtual address allocator for SDF mappings.
Allocates non-overlapping virtual addresses within protection domains.
"""

from dataclasses import dataclass
from typing import List, Optional, TYPE_CHECKING

if TYPE_CHECKING:
    from sdf_structures import ProtectionDomain


@dataclass
class VAddrRange:
    """A range of virtual addresses"""
    start: int
    end: int  # exclusive

    def size(self) -> int:
        return self.end - self.start

    def overlaps(self, other: 'VAddrRange') -> bool:
        """Check if this range overlaps with another"""
        return not (self.end <= other.start or other.end <= self.start)


class VAddrAllocator:
    """Allocates virtual addresses for a single protection domain"""

    def __init__(self, base_addr: int = 0x200000, user_top: int = 0x80000000,
                 stack_size: int = 4096, pd: Optional['ProtectionDomain'] = None):
        """
        Initialize allocator with base and max addresses.

        Args:
            base_addr: Starting virtual address (default 2MB)
            user_top: Top of user virtual address space (default 2GB)
            stack_size: Size of stack to reserve at top (default 4KB)
            pd: Optional ProtectionDomain to calculate max_vaddr from
        """
        self.base_addr = base_addr
        self.user_top = user_top
        self.stack_size = stack_size

        # Calculate max_addr using PD's method if available, otherwise manually
        if pd is not None:
            self.max_addr = pd.max_vaddr(user_top)
        else:
            # Stack occupies the highest possible virtual memory region
            # Max address for mappings is user_top - stack_size
            self.max_addr = user_top - stack_size

        self.current_addr = base_addr
        self.allocated_ranges: List[VAddrRange] = []

    def allocate(self, size: int, alignment: int = 0x1000) -> Optional[int]:
        """
        Allocate a virtual address for a mapping.

        Args:
            size: Size of the region to map
            alignment: Address alignment requirement (default 4KB)

        Returns:
            Virtual address, or None if allocation fails
        """
        # Align current address
        if self.current_addr % alignment != 0:
            self.current_addr = (self.current_addr // alignment + 1) * alignment

        # Check if we have space
        if self.current_addr + size > self.max_addr:
            return None

        vaddr = self.current_addr
        new_range = VAddrRange(vaddr, vaddr + size)

        # Verify no overlap with existing allocations
        for existing_range in self.allocated_ranges:
            if new_range.overlaps(existing_range):
                # This shouldn't happen with sequential allocation
                # but good to check
                return None

        # Record allocation
        self.allocated_ranges.append(new_range)

        # Move to next address (with some padding for safety)
        self.current_addr = vaddr + size

        return vaddr

    def reset(self):
        """Reset allocator to initial state"""
        self.current_addr = self.base_addr
        self.allocated_ranges = []

    def get_usage(self) -> dict:
        """Get allocation statistics"""
        total_allocated = sum(r.size() for r in self.allocated_ranges)
        total_available = self.max_addr - self.base_addr
        stack_top = self.user_top
        stack_bottom = self.user_top - self.stack_size

        return {
            'base_addr': hex(self.base_addr),
            'max_addr': hex(self.max_addr),
            'user_top': hex(self.user_top),
            'stack_top': hex(stack_top),
            'stack_bottom': hex(stack_bottom),
            'stack_size': self.stack_size,
            'current_addr': hex(self.current_addr),
            'total_allocated': total_allocated,
            'total_available': total_available,
            'num_mappings': len(self.allocated_ranges),
            'fragmentation': 0.0 if not self.allocated_ranges else
                           (self.current_addr - self.base_addr - total_allocated) /
                           (self.current_addr - self.base_addr)
        }


class ChannelIdAllocator:
    """Manages channel ID allocation for protection domains"""

    # Maximum channel ID per PD (0-62)
    MAX_CHANNEL_ID = 62

    def __init__(self):
        """Initialize channel ID allocator"""
        self.pd_channel_ids = {}  # pd_name -> next available channel ID

    def allocate_for_pd(self, pd_name: str) -> Optional[int]:
        """
        Allocate a channel ID for a protection domain.

        Args:
            pd_name: Protection domain name

        Returns:
            Channel ID (0-62), or None if allocation fails
        """
        if pd_name not in self.pd_channel_ids:
            self.pd_channel_ids[pd_name] = 0

        channel_id = self.pd_channel_ids[pd_name]

        if channel_id > self.MAX_CHANNEL_ID:
            return None

        self.pd_channel_ids[pd_name] += 1
        return channel_id

    def get_pd_usage(self, pd_name: str) -> dict:
        """Get channel ID usage statistics for a protection domain"""
        if pd_name not in self.pd_channel_ids:
            return {
                'allocated': 0,
                'available': self.MAX_CHANNEL_ID + 1,
                'max': self.MAX_CHANNEL_ID
            }

        allocated = self.pd_channel_ids[pd_name]
        return {
            'allocated': allocated,
            'available': self.MAX_CHANNEL_ID + 1 - allocated,
            'max': self.MAX_CHANNEL_ID
        }

    def get_system_usage(self) -> dict:
        """Get channel ID usage statistics for all protection domains"""
        return {
            pd_name: self.get_pd_usage(pd_name)
            for pd_name in self.pd_channel_ids.keys()
        }


class SystemVAddrAllocator:
    """Manages virtual address allocation for all protection domains"""

    # Architecture-specific user_top (AArch64 without hypervisor)
    USER_TOP_AARCH64 = 0x800000000000  # 128 TB for AArch64 EL1

    # Default address space layout for different PD priorities
    # All PDs share the same user_top, but start at different base addresses
    # ELF is loaded at 0x200000, so we start allocations after it
    # Leaving 1MB for ELF image (0x200000..0x300000)
    PRIORITY_BASE_ADDRS = {
        'high': 0x300000,      # 3MB - for high priority PDs (>= 200)
        'medium': 0x300000,    # 3MB - for medium priority PDs (100-199)
        'low': 0x300000,       # 3MB - for low priority PDs (< 100)
    }

    def __init__(self, arch: str = "aarch64"):
        """
        Initialize system-wide virtual address allocator.

        Args:
            arch: Target architecture ("aarch64" for now)
        """
        self.pd_allocators = {}  # pd_name -> VAddrAllocator
        self.arch = arch

        # Set user_top based on architecture (simplified for prototype)
        if arch == "aarch64":
            self.user_top = self.USER_TOP_AARCH64
        else:
            # Default fallback
            self.user_top = 0x800000000000

    def get_allocator_for_pd(self, pd_name: str, priority: int, stack_size: int = 4096) -> VAddrAllocator:
        """
        Get or create a virtual address allocator for a protection domain.

        All PDs share the same user_top (architecture-dependent), but start
        allocating from different base addresses based on priority.

        Args:
            pd_name: Protection domain name
            priority: PD priority (0-254)
            stack_size: Stack size for this PD (default 4KB)

        Returns:
            VAddrAllocator for this PD
        """
        if pd_name in self.pd_allocators:
            return self.pd_allocators[pd_name]

        # Determine base address based on priority
        # All PDs share the same user_top
        if priority >= 200:
            base_addr = self.PRIORITY_BASE_ADDRS['high']
        elif priority >= 100:
            base_addr = self.PRIORITY_BASE_ADDRS['medium']
        else:
            base_addr = self.PRIORITY_BASE_ADDRS['low']

        # Create allocator for this PD with stack reservation
        # All PDs use the same user_top (architecture-specific)
        allocator = VAddrAllocator(base_addr=base_addr, user_top=self.user_top, stack_size=stack_size)
        self.pd_allocators[pd_name] = allocator

        return allocator

    def allocate_for_pd(self, pd_name: str, priority: int, size: int,
                       alignment: int = 0x1000, stack_size: int = 4096) -> Optional[int]:
        """
        Allocate a virtual address for a mapping in a protection domain.

        Args:
            pd_name: Protection domain name
            priority: PD priority
            size: Size of the region to map
            alignment: Address alignment requirement
            stack_size: Stack size for this PD (default 4KB)

        Returns:
            Virtual address, or None if allocation fails
        """
        allocator = self.get_allocator_for_pd(pd_name, priority, stack_size)
        return allocator.allocate(size, alignment)

    def get_pd_usage(self, pd_name: str) -> dict:
        """Get allocation statistics for a protection domain"""
        if pd_name not in self.pd_allocators:
            return {}
        return self.pd_allocators[pd_name].get_usage()

    def get_system_usage(self) -> dict:
        """Get allocation statistics for all protection domains"""
        return {
            pd_name: allocator.get_usage()
            for pd_name, allocator in self.pd_allocators.items()
        }
