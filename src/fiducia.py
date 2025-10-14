#!/usr/bin/env python3
"""
Main program for Fiducia language compiler.
A wrapper around ANTLR4 commands with additional semantic validation.
"""

import sys
import os
import subprocess

__version__ = "0.1.0"

from antlr4 import *
from parser.FiduciaLexer import FiduciaLexer
from parser.FiduciaParser import FiduciaParser
from parser.FiduciaListener import FiduciaListener
from validate import FiduciaSemanticValidator
from lower import lower_ast_to_system

def _parse_to_ast(input_file):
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

def parse(input_file, show_tree=False, show_gui=False):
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

def _validate_ast(tree):
     # Run semantic validation
    validator = FiduciaSemanticValidator()
    walker = ParseTreeWalker()
    walker.walk(validator, tree)

    # Report results
    if validator.has_errors():
        validator.print_errors()
        return False
    return True

def validate(input_file):
    """
    Run semantic validation on a Fiducia file.
    """
    # Parse once
    tree = _parse_to_ast(input_file)
    print(f"✓ Parse successful: {input_file}")

    if not _validate_ast(tree):
        return False
    
    print(f"✓ Semantic validation passed: {input_file}")
    return True

def compile(input_file):
    """
    Full compilation: parse + validate + lowering.
    """
    print(f"Compiling {input_file}...")

    # Parse once
    tree = _parse_to_ast(input_file)
    print(f"✓ Parse successful: {input_file}")

    # Validate AST
    if not _validate_ast(tree):
        return False
    print(f"✓ Semantic validation passed: {input_file}")
    
    # lowering to system
    system = lower_ast_to_system(tree)
    print(f"✓ Lowed to System Structures: {input_file}")

    print(f"✓ Compilation successful: {input_file}")
    return True


def fi2xml(input_file, output_file=None):
    """
    Convert Fiducia file to SDF XML.
    """
    try:
        # Determine output file name
        if output_file is None:
            # Default: replace .fi extension with .xml
            if input_file.endswith('.fi'):
                output_file = input_file[:-3] + '.xml'
            else:
                # TODO: report an error as wrong input file provided.
                pass

        print(f"Converting {input_file} to SDF XML...")

        # Parse once
        tree = _parse_to_ast(input_file)

        # Validate AST
        if not _validate_ast(tree):
            return False

        # Lower AST to System
        system = lower_ast_to_system(tree)

        # Generate and write XML
        _write_xml(system, output_file)

        print(f"✓ Generated SDF XML: {output_file}")

        # Print statistics
        print(f"  - {len(system.memory_regions)} memory regions")
        print(f"  - {len(system.protection_domains)} protection domains")
        print(f"  - {len(system.channels)} channels")
        total_mappings = sum(len(pd.maps) for pd in system.protection_domains)
        print(f"  - {total_mappings} mappings")

        return True

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return False


def _write_xml(system, output_file):
    """
    Write System to XML file with pretty printing.

    Args:
        system: System data structure
        output_file: Output file path
    """
    import xml.etree.ElementTree as ET
    from xml.dom import minidom

    # Generate XML element tree
    root = system.to_xml()

    # Pretty print
    rough_string = ET.tostring(root, encoding='unicode')
    reparsed = minidom.parseString(rough_string)
    pretty_xml = reparsed.toprettyxml(indent="  ")

    # Add newline before each protection_domain for better readability
    lines = pretty_xml.split('\n')
    formatted_lines = []
    for line in lines:
        if '<protection_domain' in line:
            formatted_lines.append('')  # Add blank line before protection_domain
        formatted_lines.append(line)

    pretty_xml = '\n'.join(formatted_lines)

    # Write to file
    with open(output_file, 'w') as f:
        f.write(pretty_xml)


def print_usage():
    """Print usage information"""
    print("Usage: fiducia <command> <file> [options]", file=sys.stderr)
    print("\nCommands:", file=sys.stderr)
    print("  help                 Show this help message", file=sys.stderr)
    print("  version              Show version information", file=sys.stderr)
    print("  parse <file>         Parse the file and check for syntax errors", file=sys.stderr)
    print("  parse <file> -tree   Parse and show the parse tree", file=sys.stderr)
    print("  parse <file> -gui    Parse and show graphical parse tree", file=sys.stderr)
    print("  validate <file>      Run semantic validation", file=sys.stderr)
    print("  compile <file>       Parse and validate (full compilation)", file=sys.stderr)
    print("  fi2xml <file> [output]  Convert Fiducia to SDF XML", file=sys.stderr)
    print("\nExamples:", file=sys.stderr)
    print("  fiducia help", file=sys.stderr)
    print("  fiducia version", file=sys.stderr)
    print("  fiducia parse data-diode.fi", file=sys.stderr)
    print("  fiducia parse data-diode.fi -tree", file=sys.stderr)
    print("  fiducia validate data-diode.fi", file=sys.stderr)
    print("  fiducia compile data-diode.fi", file=sys.stderr)
    print("  fiducia fi2xml data-diode.fi", file=sys.stderr)
    print("  fiducia fi2xml data-diode.fi output.xml", file=sys.stderr)


def main():
    """Main entry point"""
    command = sys.argv[1] if len(sys.argv) > 1 else None

    # Handle help command
    if not command or command in ['-h', '--help', 'help']:
        print_usage()
        sys.exit(0 if command else 1)

    # Handle version command (doesn't need a file)
    if command in ['version', '--version', '-v']:
        print(f"Fiducia {__version__}")
        print("A language compiler for seL4 Microkit systems")
        sys.exit(0)

    # All other commands need a file argument
    if len(sys.argv) < 3:
        print_usage()
        sys.exit(1)

    input_file = sys.argv[2]

    if command == 'parse':
        show_tree = '-tree' in sys.argv
        show_gui = '-gui' in sys.argv
        success = parse(input_file, show_tree, show_gui)
    elif command == 'validate':
        success = validate(input_file)
    elif command == 'compile':
        success = compile(input_file)
    elif command == 'fi2xml':
        output_file = sys.argv[3] if len(sys.argv) > 3 else None
        success = fi2xml(input_file, output_file)
    else:
        print(f"Unknown command: {command}", file=sys.stderr)
        print_usage()
        sys.exit(1)

    sys.exit(0 if success else 1)


if __name__ == '__main__':
    main()
