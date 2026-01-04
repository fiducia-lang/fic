#!/usr/bin/env python3
"""
Test runner for Fiducia validation tests.
Runs validation on .fi test files and checks expected outcomes.
"""

import sys
import os
import glob
import subprocess

# Add src and build directories to path
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'src'))

from fiducia import _parse, _validate
from antlr4 import ParseTreeWalker


def parse_expected_errors(filepath):
    """Parse the expected error count from test file comments"""
    with open(filepath, 'r') as f:
        for line in f:
            if 'Expected:' in line:
                if 'No errors' in line or '0 errors' in line:
                    return 0
                # Extract number from "Expected: N errors"
                parts = line.split('errors')
                if len(parts) > 0:
                    num_str = parts[0].split(':')[-1].strip()
                    try:
                        return int(num_str)
                    except ValueError:
                        pass
    return None


def run_test(filepath):
    """Run validation on a test file and check results"""
    test_name = os.path.basename(filepath)
    expected_errors = parse_expected_errors(filepath)

    if expected_errors is None:
        print(f"⚠️  {test_name}: No expected error count found in comments")
        return False

    # Capture validation result
    import io
    from contextlib import redirect_stdout, redirect_stderr

    stdout_capture = io.StringIO()
    stderr_capture = io.StringIO()

    with redirect_stdout(stdout_capture), redirect_stderr(stderr_capture):
        # Parse the file first
        tree = _parse(filepath)
        if tree is None:
            # Parse failed
            result = False
        else:
            # Validate with walker and tree
            walker = ParseTreeWalker()
            result = _validate(walker, tree)

    # Count actual errors from stderr
    stderr_content = stderr_capture.getvalue()
    actual_errors = stderr_content.count('Semantic Error:')

    # Check if result matches expectation
    expected_pass = (expected_errors == 0)
    actual_pass = result

    if expected_pass == actual_pass and actual_errors == expected_errors:
        print(f"✓ {test_name}: PASSED (expected {expected_errors} errors, got {actual_errors})")
        return True
    else:
        print(f"✗ {test_name}: FAILED")
        print(f"  Expected: {expected_errors} errors, pass={expected_pass}")
        print(f"  Got: {actual_errors} errors, pass={actual_pass}")
        if stderr_content:
            print(f"  Errors:\n{stderr_content}")
        return False


def run_python_tests():
    """Run Python unit tests"""
    test_dir = os.path.dirname(__file__)
    test_files = sorted(glob.glob(os.path.join(test_dir, 'test_*.py')))

    if not test_files:
        return 0, 0

    print(f"\nRunning {len(test_files)} Python unit test(s)...\n")

    passed = 0
    failed = 0

    for test_file in test_files:
        test_name = os.path.basename(test_file)
        result = subprocess.run(['python3', test_file], capture_output=True, text=True)

        if result.returncode == 0:
            print(f"✓ {test_name}: PASSED")
            passed += 1
        else:
            print(f"✗ {test_name}: FAILED")
            if result.stdout:
                print(result.stdout)
            if result.stderr:
                print(result.stderr, file=sys.stderr)
            failed += 1

    return passed, failed


def main():
    """Run all tests in the tests directory"""
    test_dir = os.path.dirname(__file__)

    # Run Fiducia validation tests
    test_files = sorted(glob.glob(os.path.join(test_dir, '*.fi')))

    if not test_files:
        print("No .fi test files found")
        fi_passed = 0
        fi_failed = 0
    else:
        print(f"Running {len(test_files)} Fiducia validation test(s)...\n")

        fi_passed = 0
        fi_failed = 0

        for test_file in test_files:
            if run_test(test_file):
                fi_passed += 1
            else:
                fi_failed += 1

    # Run Python unit tests
    py_passed, py_failed = run_python_tests()

    # Summary
    total_passed = fi_passed + py_passed
    total_failed = fi_failed + py_failed

    print(f"\n{'='*60}")
    print(f"Fiducia validation: {fi_passed} passed, {fi_failed} failed")
    print(f"Python unit tests:  {py_passed} passed, {py_failed} failed")
    print(f"{'='*60}")
    print(f"Total: {total_passed} passed, {total_failed} failed")
    print(f"{'='*60}")

    return 0 if total_failed == 0 else 1


if __name__ == '__main__':
    sys.exit(main())
