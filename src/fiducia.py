#!/usr/bin/env python3
"""
Main program for Fiducia language compiler.
A wrapper around ANTLR4 commands with additional semantic validation.
"""

import sys
import os
import subprocess

__version__ = "0.3.0"

from antlr4 import *
from parser.FiduciaLexer import FiduciaLexer
from parser.FiduciaParser import FiduciaParser
from validate import FiduciaSemanticValidator
from lower import FiduciaLowering
from typecheck import FiduciaTypeChecker

def _parse(input_file):
    """
    Parse Fiducia file into AST.

    Args:
        input_file: Path to Fiducia source file

    Returns:
        Parse tree (AST) or None on failure
    """
    try:
        # Create lexer and parser
        input_stream = FileStream(input_file)
        lexer = FiduciaLexer(input_stream)
        stream = CommonTokenStream(lexer)
        parser = FiduciaParser(stream)

        tree = parser.program()
        print(f"✓ Parse successful!")
        return tree

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return None
    
def _validate(walker, tree):
    """
    Validate Fiducia file semantically.
    """

    try:
        validator = FiduciaSemanticValidator()
        walker.walk(validator, tree)
        if validator.has_errors():
            validator.print_errors()
            return False

        print(f"✓ Semantic validation passed!")
        return True

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return False   

def _type_check(walker, tree):
    """
    Type check Fiducia file for information flow.
    """

    try:
        type_checker = FiduciaTypeChecker()
        walker.walk(type_checker, tree)
        if type_checker.has_errors():
            type_checker.print_errors()
            return False

        print(f"✓ Type checking passed!")
        return True

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return False 

def _lower(walker, tree):
    """
    Lower Fiducia AST to system data structures.
    """

    try:
        lowering = FiduciaLowering()
        walker.walk(lowering, tree)
        print(f"✓ Lowering to system structures completed!")
        return lowering.system

    except Exception as e:
        print(f"Error: {e}", file=sys.stderr)
        import traceback
        traceback.print_exc()
        return None
    
def compile(input_file):
    """
    Full compilation: parse + validate + lowering.
    """
    print(f"Compiling {input_file}...")

    # fi -> AST
    tree = _parse(input_file)
    if tree is None:
        return None # Parse failed  
    walker = ParseTreeWalker()
    
    # AST -> data validation
    validated = _validate(walker, tree)
    if not validated:
        return None # Validation failed

     # AST -> type checking (information flow)
    type_checked = _type_check(walker, tree)
    if not type_checked:
        return None # Type checking failed
    
    # AST -> lowering to system descriptions
    sdf = _lower(walker, tree)
    if sdf is None:
        return None # Lowering failed

    print(f"✓ Compilation successful!")
    return sdf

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
        system = compile(input_file)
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
