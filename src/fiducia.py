#!/usr/bin/env python3
"""
Main program for Fiducia language compiler.
A wrapper around ANTLR4 commands with additional semantic validation.
"""

import sys
import os
import subprocess

__version__ = "0.2.1"

from antlr4 import *
from parser.FiduciaLexer import FiduciaLexer
from parser.FiduciaParser import FiduciaParser
from parser.FiduciaListener import FiduciaListener
from validate import FiduciaSemanticValidator
from lower import FiduciaLowering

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


def _compile(input_file):
    """
    Full compilation: parse + validate + lowering.
    """
    print(f"Compiling {input_file}...")

    # fi -> AST
    try:
        # Create lexer and parser
        input_stream = FileStream(input_file)
        lexer = FiduciaLexer(input_stream)
        stream = CommonTokenStream(lexer)
        parser = FiduciaParser(stream)

        tree = parser.program()
        print(f"✓ Parse successful")

        # walk the AST
        walker = ParseTreeWalker()

        # AST -> data validation
        validator = FiduciaSemanticValidator()
        walker.walk(validator, tree)
        if validator.has_errors():
            validator.print_errors()
            return None

        print(f"✓ Semantic validation passed: {input_file}")

        # AST -> lowering to system
        lowering = FiduciaLowering()
        walker.walk(lowering, tree)
        print(f"✓ Lowed to System Structures: {input_file}")

        print(f"✓ Compilation successful: {input_file}")
        return lowering.system

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return None

def compile(input_file):
    """
    Compile Fiducia file: parse + validate + lowering.
    """
    system = _compile(input_file)
    return system is not None

def fi2sdf(input_file, output_file=None):
    """
    Convert Fiducia file to SDF/XML.
    """
    try:
        # Determine output file name
        if output_file is None:
            # Default: replace .fi extension with .system
            if input_file.endswith('.fi'):
                output_file = input_file[:-3] + '.system'
            else:
                print(f"error: Input file must be a fiducia program ending with .fi", file=sys.stderr)
                return False

        print(f"Converting {input_file} to System Description File (SDF)...")

        # fi -> system
        system = _compile(input_file)
        if system is None:
            return False

        # system -> sdf/xml
        _write_xml(system, output_file)

        print(f"✓ Generated SDF: {output_file}")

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
    Write System to SDF file with pretty printing.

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
    print("Usage: fic <INPUT> [OPTIONS]", file=sys.stderr)
    print("\nOptions:", file=sys.stderr)
    print("  -h, --help           Show this help message", file=sys.stderr)
    print("  -v, --version        Show version information", file=sys.stderr)
    print("  -o <FILE>            Write output to <FILE>", file=sys.stderr)
    print("  --emit=sdf           Emit SDF (default: compile only)", file=sys.stderr)
    print("\nExamples:", file=sys.stderr)
    print("  fic datadiode.fi                    # Compile and validate", file=sys.stderr)
    print("  fic datadiode.fi --emit=sdf         # Generate *.system", file=sys.stderr)
    print("  fic datadiode.fi --emit=sdf -o output.system", file=sys.stderr)


def main():
    """Main entry point"""
    # Handle no arguments or help/version flags
    if len(sys.argv) < 2:
        print_usage()
        sys.exit(1)

    if sys.argv[1] in ['-h', '--help']:
        print_usage()
        sys.exit(0)

    if sys.argv[1] in ['-v', '--version']:
        print(f"fic {__version__}")
        print("Fiducia language compiler for seL4 Microkit systems")
        sys.exit(0)

    # First argument is the input file
    input_file = sys.argv[1]

    # Parse options after input file
    emit_sdf = False
    output_file = None
    i = 2

    while i < len(sys.argv):
        arg = sys.argv[i]

        if arg == '-o':
            if i + 1 >= len(sys.argv):
                print("Error: -o requires an argument", file=sys.stderr)
                sys.exit(1)
            output_file = sys.argv[i + 1]
            i += 2
        elif arg.startswith('--emit='):
            emit_type = arg.split('=', 1)[1]
            if emit_type == 'sdf':
                emit_sdf = True
            else:
                print(f"Error: Unknown emit type '{emit_type}'", file=sys.stderr)
                sys.exit(1)
            i += 1
        else:
            print(f"Error: Unknown option '{arg}'", file=sys.stderr)
            print_usage()
            sys.exit(1)

    # Execute based on options
    if emit_sdf:
        success = fi2sdf(input_file, output_file)
    else:
        success = compile(input_file)

    sys.exit(0 if success else 1)


if __name__ == '__main__':
    main()
