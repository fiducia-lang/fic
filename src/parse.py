#!/usr/bin/env python3
"""
Fiducia parser.
Provides shared parsing functionality for all compiler passes.
"""

import sys
import os

# Add build directory to path for generated parser files
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'build'))

from antlr4 import *
from FiduciaLexer import FiduciaLexer
from FiduciaParser import FiduciaParser


def parse_to_ast(input_file):
    """
    Parse a Fiducia file to AST.

    Args:
        input_file: Path to .fi file

    Returns:
        Parse tree (AST) that can be walked by listeners
    """
    try:
        # Create lexer and parser
        input_stream = FileStream(input_file)
        lexer = FiduciaLexer(input_stream)
        stream = CommonTokenStream(lexer)
        parser = FiduciaParser(stream)

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        return False

    # Parse the input
    tree = parser.program()

    return tree


if __name__ == '__main__':
    if len(sys.argv) < 2:
        print("Usage: python3 parse.py <input-file>", file=sys.stderr)
        sys.exit(1)

    input_file = sys.argv[1]
    tree = parse_to_ast(input_file)
    print(f"✓ Parsed {input_file} successfully")
    print(f"  AST root: {tree}")
