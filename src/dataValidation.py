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

VALID_PAGE_SIZES = {
    0x1000,      # 4096 bytes (4KiB)
    0x200000     # 2097152 bytes (2MiB)
}

class FiduciaSemanticValidator(FiduciaListener):
    def __init__(self):
        self.errors = []
        self.channel_count = 0  # Track total channel count
        self.current_module = None
        self.pd_channel_counts = {}  # pd_name -> channel count

    def exitMemoryRegionDecl(self, ctx):
        """Validate memory region declarations"""
        self._validate_page_size(ctx)
        # Add more validation methods here as needed
        # self._validate_page_count(ctx)
        self._validate_phys_addr(ctx)

    def _validate_page_size(self, ctx):
        """Validate pageSize must be supported paga sizes"""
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

    def _validate_phys_addr(self, ctx):
        """Validate physAddr must be aligned to pageSize"""
                    # Skip validation if either is empty (skipped with ,,)
        if not ctx.physAddr:
            return
        
        if ctx.pageSize:
            page_size_text = ctx.pageSize.text
            clean_hex = page_size_text.replace('0x', '').replace('_', '')
            page_size = int(clean_hex, 16)
        else:
            page_size_text = " 0x1000 (default)"
            page_size = 4096 # default page size is the smallest page supported    

        try:
            phys_addr_text = ctx.physAddr.text
            clean_phys = phys_addr_text.replace('0x', '').replace('_', '')
            phys_addr = int(clean_phys, 16)

            if phys_addr % page_size != 0:
                line = ctx.physAddr.line
                col = ctx.physAddr.column
                self.errors.append(
                    f"Line {line}:{col} - physAddr '{phys_addr_text}' is not aligned to "
                    f"pageSize '{page_size_text}'"
                )
        except ValueError:
            line = ctx.physAddr.line
            col = ctx.physAddr.column
            self.errors.append(
                f"Line {line}:{col} - Invalid hex number format: '{phys_addr_text}' or '{page_size_text}'"
            )
    
    def exitMappingDecl(self, ctx):
        """Validate mapping declarations"""
        self._validate_permission(ctx)

    def _validate_permission(self, ctx):
        """Validate permission must be one of the allowed values"""
        allowed_permissions = {"r", "x", "rw", "rx", "wx", "rwx"} # A standalone `write` permission is problematic

        if ctx.permission:
            # Remove quotes from STRING token
            permission = ctx.permission.text.strip('"')
            if permission not in allowed_permissions:
                line = ctx.permission.line
                col = ctx.permission.column
                self.errors.append(
                    f"Line {line}:{col} - Invalid permission '{permission}'. "
                    f"Must be one of {', '.join(allowed_permissions)}"
                )
    
    def exitSetvarStatement(self, ctx):
        """Validate setvar statements"""
        self._validate_setvar_value(ctx)

    def _validate_setvar_value(self, ctx):
        """Validate setvar valuetype must be one of the allowed values"""
        allowed_values = {"vaddr", "paddr", "size"}

        if ctx.valuetype:
            # Remove quotes from STRING token
            valuetype = ctx.valuetype.text.strip('"')
            if valuetype not in allowed_values:
                line = ctx.valuetype.line
                col = ctx.valuetype.column
                self.errors.append(
                    f"Line {line}:{col} - Invalid setvar valuetype '{valuetype}'. "
                    f"Must be one of {', '.join(allowed_values)}"
                )   
    
    def exitProtectionDomainDecl(self, ctx):
        """Validate protection domain declarations"""
        self._validate_budget_period(ctx)

    def exitAsyncChannelDecl(self, ctx):
        """Validate async channel declarations"""
        self._validate_channel_ids(ctx)

    def exitSyncChannelDecl(self, ctx):
        """Validate sync channel declarations"""
        self._validate_channel_ids(ctx)

    def _validate_channel_ids(self, ctx):
        """Validate that we don't exceed max channel IDs (0-62)"""
        # Each channel uses 2 IDs (one for each endpoint)
        self.channel_count += 2

        # Check if we've exceeded the max channel ID (62)
        if self.channel_count > 63:  # 0-62 = 63 total IDs
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Too many channels. Maximum channel ID is 62 "
                f"(current allocation would reach {self.channel_count - 1})"
            )

    def _validate_budget_period(self, ctx):
        """Validate budget <= period"""
        if not ctx.budget and not ctx.period:
            return
        elif not ctx.budget and ctx.period:
            # budget defaults to 1000
            period = int(ctx.period.text.replace('_', ''))
            if period < 1000:
                line = ctx.period.line
                col = ctx.period.column
                self.errors.append(
                    f"Line {line}:{col} - period ({period}) must be >= default budget (1000)"
                )
        elif ctx.budget and ctx.period:
            budget = int(ctx.budget.text.replace('_', ''))
            period = int(ctx.period.text.replace('_', ''))

            if period < budget:
                line = ctx.period.line
                col = ctx.period.column
                self.errors.append(
                    f"Line {line}:{col} - period ({period}) must be >= budget ({budget})"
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
