#!/usr/bin/env python3
"""Integration tests for Fiducia compiler."""

import sys
import os
import subprocess

sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'src'))
from fiducia import compile, fi2sdf


def test_datadiode_compilation():
    """Test compilation of datadiode.fi using API"""
    test_dir = os.path.dirname(__file__)
    datadiode_file = os.path.join(test_dir, 'datadiode.fi')

    assert os.path.exists(datadiode_file), "datadiode.fi not found"

    system = compile(datadiode_file)
    assert system is not None, "Compilation error in datadiode.fi"


def test_datadiode_sdf_generation():
    """Test SDF generation for datadiode.fi using API"""
    test_dir = os.path.dirname(__file__)
    datadiode_file = os.path.join(test_dir, 'datadiode.fi')

    assert os.path.exists(datadiode_file), "datadiode.fi not found"

    # SDF generation should succeed
    sdf_output = fi2sdf(datadiode_file)

    # Verify that SDF was generated successfully
    assert sdf_output is not False, "SDF generation should succeed"


def test_cli_compilation():
    """Test fic command-line compilation"""
    test_dir = os.path.dirname(__file__)
    datadiode_file = os.path.join(test_dir, 'datadiode.fi')
    project_root = os.path.join(test_dir, '..')

    result = subprocess.run(
        ['python3', os.path.join(project_root, 'src', 'fiducia.py'), datadiode_file],
        capture_output=True,
        text=True,
        cwd=project_root
    )

    # Should parse and validate successfully (returncode 0)
    assert result.returncode == 0, "Compilation should succeed"


def test_cli_sdf_generation():
    """Test fic command-line SDF generation with --emit=sdf"""
    test_dir = os.path.dirname(__file__)
    datadiode_file = os.path.join(test_dir, 'datadiode.fi')
    project_root = os.path.join(test_dir, '..')

    result = subprocess.run(
        ['python3', os.path.join(project_root, 'src', 'fiducia.py'), datadiode_file, '--emit=sdf'],
        capture_output=True,
        text=True,
        cwd=project_root
    )

    # Should succeed
    assert result.returncode == 0, "SDF generation should succeed"
