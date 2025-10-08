#!/usr/bin/env python3
"""
Test runner for Fiducia validation tests.
Runs validation on .fi test files and checks expected outcomes.
"""

import sys
import os
import glob

# Add src and build directories to path
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'src'))

from dataValidation import validate_file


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
        result = validate_file(filepath)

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


def main():
    """Run all tests in the tests directory"""
    test_dir = os.path.dirname(__file__)
    test_files = sorted(glob.glob(os.path.join(test_dir, '*.fi')))

    if not test_files:
        print("No test files found")
        return 1

    print(f"Running {len(test_files)} test(s)...\n")

    passed = 0
    failed = 0

    for test_file in test_files:
        if run_test(test_file):
            passed += 1
        else:
            failed += 1

    print(f"\n{'='*60}")
    print(f"Results: {passed} passed, {failed} failed")
    print(f"{'='*60}")

    return 0 if failed == 0 else 1


if __name__ == '__main__':
    sys.exit(main())
