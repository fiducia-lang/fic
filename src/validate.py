#!/usr/bin/env python3
"""
Semantic validator for Fiducia language.
Validates constraints that cannot be expressed in the grammar.
"""

import sys
import os

# Add build directory to path for generated parser files
# Go up one level from src/ to project root, then into build/
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'build'))

from antlr4 import *
from FiduciaLexer import FiduciaLexer
from FiduciaParser import FiduciaParser
from FiduciaListener import FiduciaListener

VALID_PAGE_SIZES = {0x1000, 0x200000}

class FiduciaSemanticValidator(FiduciaListener):
    def __init__(self):
        self.errors = []

    def exitMemoryRegionDecl(self, ctx):
        """Validate pageSize in memory region declarations"""
        # Check if pageSize is present
        if ctx.pageSize:
            page_size_text = ctx.pageSize.text

            # Skip validation if pageSize is empty (skipped with ,,)
            if not page_size_text:
                return

            try:
                # Parse hex number (remove 0x prefix and underscores)
                clean_hex = page_size_text.replace('0x', '').replace('_', '')
                page_size = int(clean_hex, 16)

                if page_size not in VALID_PAGE_SIZES:
                    line = ctx.pageSize.line
                    col = ctx.pageSize.column
                    self.errors.append(
                        f"Line {line}:{col} - Invalid pageSize '{page_size_text}'. "
                        f"Must be 0x1000 or 0x200000"
                    )
            except ValueError:
                line = ctx.pageSize.line
                col = ctx.pageSize.column
                self.errors.append(
                    f"Line {line}:{col} - Invalid hex number format: '{page_size_text}'"
                )

    def has_errors(self):
        return len(self.errors) > 0

    def print_errors(self):
        for error in self.errors:
            print(f"Semantic Error: {error}", file=sys.stderr)


def validate_file(input_file):
    """Validate a Fiducia file and return True if valid, False otherwise"""
    # Create lexer and parser
    input_stream = FileStream(input_file)
    lexer = FiduciaLexer(input_stream)
    stream = CommonTokenStream(lexer)
    parser = FiduciaParser(stream)

    # Parse the input
    tree = parser.program()

    # Run semantic validation
    validator = FiduciaSemanticValidator()
    walker = ParseTreeWalker()
    walker.walk(validator, tree)

    # Report results
    if validator.has_errors():
        validator.print_errors()
        return False
    else:
        print("✓ Semantic validation passed!")
        return True


if __name__ == '__main__':
    if len(sys.argv) < 2:
        print("Usage: python3 validate.py <input-file>", file=sys.stderr)
        sys.exit(1)

    input_file = sys.argv[1]

    if validate_file(input_file):
        sys.exit(0)
    else:
        sys.exit(1)
