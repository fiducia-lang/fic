#!/usr/bin/env python3
"""
Main program for Fiducia language compiler.
A wrapper around ANTLR4 commands with additional semantic validation.
"""

import sys
import os
import subprocess

# Add build directory to path for generated parser files
# Go up one level from src/ to project root, then into build/
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'build'))

from antlr4 import *
from FiduciaLexer import FiduciaLexer
from FiduciaParser import FiduciaParser
from dataValidation import FiduciaSemanticValidator


def parse_file(input_file, show_tree=False, show_gui=False):
    """
    Parse a Fiducia file using antlr4-parse.
    Optionally show parse tree or GUI.
    """
    cmd = ['antlr4-parse', 'Fiducia.g4', 'program', input_file]

    if show_tree:
        cmd.append('-tree')
    elif show_gui:
        cmd.append('-gui')

    result = subprocess.run(cmd, capture_output=True, text=True)

    if result.stdout:
        print(result.stdout)
    if result.stderr:
        print(result.stderr, file=sys.stderr)
        return False

    if not show_tree and not show_gui:
        print(f"✓ Parse successful: {input_file}")

    return result.returncode == 0


def validate_file(input_file):
    """
    Run semantic validation on a Fiducia file.
    """
    try:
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

        if validator.has_errors():
            validator.print_errors()
            return False
        else:
            print(f"✓ Semantic validation passed: {input_file}")
            return True

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        return False


def compile_file(input_file):
    """
    Full compilation: parse + validate.
    """
    print(f"Compiling {input_file}...")

    # First parse
    if not parse_file(input_file):
        return False

    # Then validate
    if not validate_file(input_file):
        return False

    print(f"✓ Compilation successful: {input_file}")
    return True


def print_usage():
    """Print usage information"""
    print("Usage: python3 fiducia.py <command> <file> [options]", file=sys.stderr)
    print("\nCommands:", file=sys.stderr)
    print("  parse <file>         Parse the file and check for syntax errors", file=sys.stderr)
    print("  parse <file> -tree   Parse and show the parse tree", file=sys.stderr)
    print("  parse <file> -gui    Parse and show graphical parse tree", file=sys.stderr)
    print("  validate <file>      Run semantic validation", file=sys.stderr)
    print("  compile <file>       Parse and validate (full compilation)", file=sys.stderr)
    print("\nExamples:", file=sys.stderr)
    print("  python3 fiducia.py parse data-diode.fi", file=sys.stderr)
    print("  python3 fiducia.py parse data-diode.fi -tree", file=sys.stderr)
    print("  python3 fiducia.py validate data-diode.fi", file=sys.stderr)
    print("  python3 fiducia.py compile data-diode.fi", file=sys.stderr)


def main():
    """Main entry point"""
    # Check for help flag
    if len(sys.argv) < 2 or sys.argv[1] in ['-h', '--help', 'help']:
        print_usage()
        sys.exit(0 if len(sys.argv) > 1 else 1)

    if len(sys.argv) < 3:
        print_usage()
        sys.exit(1)

    command = sys.argv[1]
    input_file = sys.argv[2]

    if command == 'parse':
        show_tree = '-tree' in sys.argv
        show_gui = '-gui' in sys.argv
        success = parse_file(input_file, show_tree, show_gui)
    elif command == 'validate':
        success = validate_file(input_file)
    elif command == 'compile':
        success = compile_file(input_file)
    else:
        print(f"Unknown command: {command}", file=sys.stderr)
        print_usage()
        sys.exit(1)

    sys.exit(0 if success else 1)


if __name__ == '__main__':
    main()
