#!/usr/bin/env python3
"""Unit tests for Fiducia compiler components."""

import sys
import os
import glob
import io
from contextlib import redirect_stdout, redirect_stderr
import pytest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'src'))
from fiducia import _parse, _validate, _type_check, _compile
from structure import MemoryRegion, Mapping, ProtectionDomain
from antlr4 import ParseTreeWalker


# =============================================================================
# Validation Tests
# =============================================================================

def parse_expected_errors(filepath):
    """Parse expected error count from test file comments."""
    with open(filepath, 'r') as f:
        for line in f:
            if 'Expected:' in line:
                if 'No errors' in line or '0 errors' in line:
                    return 0
                try:
                    return int(line.split('errors')[0].split(':')[-1].strip())
                except (ValueError, IndexError):
                    pass
    return None


test_dir = os.path.dirname(__file__)
validation_files = sorted(glob.glob(os.path.join(test_dir, 'unit_tests', 'validation_*.fi')))


@pytest.mark.parametrize("test_file", validation_files, ids=[os.path.basename(f) for f in validation_files])
def test_validation(test_file):
    """Run validation test and verify error count."""
    expected_errors = parse_expected_errors(test_file)
    assert expected_errors is not None, f"No expected error count in {test_file}"

    # Capture output
    with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as stderr:
        tree = _parse(test_file)
        result = _validate(ParseTreeWalker(), tree) if tree else False
        actual_errors = stderr.getvalue().count('Semantic Error:')

    # Verify results
    assert result == (expected_errors == 0), f"Expected {'pass' if expected_errors == 0 else 'fail'}, got {'pass' if result else 'fail'}"
    assert actual_errors == expected_errors, f"Expected {expected_errors} errors, got {actual_errors}"


# =============================================================================
# Type Checking Tests
# =============================================================================

type_checking_files = sorted(glob.glob(os.path.join(test_dir, 'unit_tests', 'type_checking_*.fi')))


@pytest.mark.parametrize("test_file", type_checking_files, ids=[os.path.basename(f) for f in type_checking_files])
def test_type_checking(test_file):
    """Run type checking test and verify error count."""
    # Count expected errors (marked with // INVALID comments)
    with open(test_file) as f:
        expected_errors = f.read().count('// INVALID')

    # Run type checker and capture stderr
    with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()) as stderr:
        tree = _parse(test_file)
        result = _type_check(ParseTreeWalker(), tree) if tree else False
        actual_errors = stderr.getvalue().count('Type Error:')

    # Verify results
    assert result == (expected_errors == 0), f"Expected {'pass' if expected_errors == 0 else 'fail'}, got {'pass' if result else 'fail'}"
    assert actual_errors == expected_errors, f"Expected {expected_errors} type errors, got {actual_errors}"

# =============================================================================
# Virtual Address Allocation Tests
# =============================================================================

vaddr_allocate_files = sorted(glob.glob(os.path.join(test_dir, 'unit_tests', 'vaddr_*.fi')))

@pytest.mark.parametrize("test_file", vaddr_allocate_files, ids=[os.path.basename(f) for f in vaddr_allocate_files])
def test_vaddr_allocation(test_file):
    """Test virtual address allocation scenarios."""
    # Compile the test file
    system = _compile(test_file)
    assert system is not None, "Compilation failed"

    # check each PD mapping exists, starts from base address, aligns with pagesize and no overlaps
    for pd in system.protection_domains:
        # NOTE: This base address is coupled with the allocator implementation
        # We should aim to decouple this in the future.
        current_vaddr = 0x300000
        # Sort mappings by vaddr to check for overlap
        sorted_maps = sorted(pd.maps, key=lambda m: m.vaddr)
        for mapping in sorted_maps:
            # Check starting address is not before the base address
            assert mapping.vaddr >= current_vaddr, f"Mapping in PD {pd.name} has invalid start address"

            # Check alignment
            assert mapping.vaddr % mapping.mr.page_size.value == 0, f"Mapping in PD {pd.name} not aligned to pagesize"

            # Update current_vaddr for next mapping
            current_vaddr = mapping.vaddr + mapping.mr.size
