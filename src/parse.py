#!/usr/bin/env python3
"""
Fiducia parser.
Provides shared parsing functionality for all compiler passes.
"""

import sys
import os

from antlr4 import *
from parser.FiduciaLexer import FiduciaLexer
from parser.FiduciaParser import FiduciaParser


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
    sys.exit(1)  # This file is not meant to be run directly
