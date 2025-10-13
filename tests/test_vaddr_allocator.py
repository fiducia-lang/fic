#!/usr/bin/env python3
"""
Test cases for virtual address allocator.
"""

import sys
import os

# Add src directory to path
src_path = os.path.join(os.path.dirname(__file__), '..', 'src')
sys.path.insert(0, src_path)

# Now we can import
from allocator import SystemVAddrAllocator, VAddrAllocator


def test_basic_allocation():
    """Test basic virtual address allocation"""
    print("Testing basic allocation...")

    sys_allocator = SystemVAddrAllocator()

    # Test allocation for a single PD
    pd_name = "test_pd"
    vaddr1 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x1000)
    vaddr2 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x1000)

    # Check allocations are sequential and aligned
    assert vaddr1 == 0x200000, f"First allocation should be at base address, got {hex(vaddr1)}"
    assert vaddr2 == 0x201000, f"Second allocation should follow first, got {hex(vaddr2)}"

    print(f"  ✓ First allocation: {hex(vaddr1)}")
    print(f"  ✓ Second allocation: {hex(vaddr2)}")


def test_alignment():
    """Test address alignment"""
    print("\nTesting alignment...")

    sys_allocator = SystemVAddrAllocator()
    pd_name = "test_pd"

    # Allocate with 4KB alignment
    vaddr1 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x1000, alignment=0x1000)
    assert vaddr1 % 0x1000 == 0, f"Address should be 4KB aligned: {hex(vaddr1)}"
    print(f"  ✓ 4KB aligned allocation: {hex(vaddr1)}")

    # Allocate with 2MB alignment
    vaddr2 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x200000, alignment=0x200000)
    assert vaddr2 % 0x200000 == 0, f"Address should be 2MB aligned: {hex(vaddr2)}"
    print(f"  ✓ 2MB aligned allocation: {hex(vaddr2)}")


def test_multiple_pds():
    """Test allocations across multiple PDs"""
    print("\nTesting multiple PDs...")

    sys_allocator = SystemVAddrAllocator()

    # Allocate for different PDs
    pd1_vaddr = sys_allocator.allocate_for_pd("pd1", priority=199, size=0x1000)
    pd2_vaddr = sys_allocator.allocate_for_pd("pd2", priority=100, size=0x1000)
    pd3_vaddr = sys_allocator.allocate_for_pd("pd3", priority=50, size=0x1000)

    # All should start at same base (isolated address spaces)
    assert pd1_vaddr == 0x200000, f"PD1 should start at base: {hex(pd1_vaddr)}"
    assert pd2_vaddr == 0x200000, f"PD2 should start at base: {hex(pd2_vaddr)}"
    assert pd3_vaddr == 0x200000, f"PD3 should start at base: {hex(pd3_vaddr)}"

    print(f"  ✓ PD1 (priority 199): {hex(pd1_vaddr)}")
    print(f"  ✓ PD2 (priority 100): {hex(pd2_vaddr)}")
    print(f"  ✓ PD3 (priority 50):  {hex(pd3_vaddr)}")


def test_no_overlap_within_pd():
    """Test that allocations within a PD don't overlap"""
    print("\nTesting no overlap within PD...")

    sys_allocator = SystemVAddrAllocator()
    pd_name = "test_pd"

    # Allocate multiple regions
    vaddr1 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x1000)
    vaddr2 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x200000)
    vaddr3 = sys_allocator.allocate_for_pd(pd_name, priority=100, size=0x1000)

    # Check no overlap
    assert vaddr2 >= vaddr1 + 0x1000, "Second allocation should not overlap first"
    assert vaddr3 >= vaddr2 + 0x200000, "Third allocation should not overlap second"

    print(f"  ✓ Allocation 1: {hex(vaddr1)} - {hex(vaddr1 + 0x1000)}")
    print(f"  ✓ Allocation 2: {hex(vaddr2)} - {hex(vaddr2 + 0x200000)}")
    print(f"  ✓ Allocation 3: {hex(vaddr3)} - {hex(vaddr3 + 0x1000)}")


def test_realistic_scenario():
    """Test realistic allocation scenario from data-diode example"""
    print("\nTesting realistic scenario...")

    sys_allocator = SystemVAddrAllocator()

    # High priority PD (eth_outer)
    pd1 = "eth_outer"
    vaddr1 = sys_allocator.allocate_for_pd(pd1, priority=99, size=0x1000)  # ring_buffer
    vaddr2 = sys_allocator.allocate_for_pd(pd1, priority=99, size=0x200000)  # packet_buffer
    print(f"{pd1} (priority 99):")
    print(f"  Allocation 1 (4KB):  {hex(vaddr1)}")
    print(f"  Allocation 2 (2MB):  {hex(vaddr2)}")

    # Medium priority PD (ddiode)
    pd2 = "dd"
    vaddr3 = sys_allocator.allocate_for_pd(pd2, priority=100, size=0x200000)
    print(f"{pd2} (priority 100):")
    print(f"  Allocation 1 (2MB):  {hex(vaddr3)}")

    # High priority PD (eth_inner)
    pd3 = "eth_inner"
    vaddr4 = sys_allocator.allocate_for_pd(pd3, priority=199, size=0x1000)
    print(f"{pd3} (priority 199):")
    print(f"  Allocation 1 (4KB):  {hex(vaddr4)}")

    # Verify statistics
    stats = sys_allocator.get_system_usage()
    assert len(stats) == 3, f"Should have 3 PDs, got {len(stats)}"
    print(f"\n  ✓ Total PDs: {len(stats)}")


def main():
    """Run all tests"""
    print("=" * 60)
    print("Virtual Address Allocator Tests")
    print("=" * 60)

    tests = [
        test_basic_allocation,
        test_alignment,
        test_multiple_pds,
        test_no_overlap_within_pd,
        test_realistic_scenario
    ]

    passed = 0
    failed = 0

    for test in tests:
        try:
            test()
            passed += 1
        except AssertionError as e:
            print(f"\n  ✗ Test failed: {e}")
            failed += 1
        except Exception as e:
            print(f"\n  ✗ Test error: {e}")
            failed += 1

    print("\n" + "=" * 60)
    print(f"Results: {passed} passed, {failed} failed")
    print("=" * 60)

    return 0 if failed == 0 else 1


if __name__ == '__main__':
    sys.exit(main())
