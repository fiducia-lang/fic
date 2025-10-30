#!/usr/bin/env python3
"""
Information Flow Type Checker for Fiducia language.
Enforces security policies on assignments with High/Low labels.

Security Policy:
- High → High: OK
- Low → Low: OK
- Low → High: OK (information flows upward in lattice)
- High → Low: ERROR (prevents information leakage)
"""

import sys
from antlr4 import *
from parser.FiduciaListener import FiduciaListener
from structure import SecurityLabel


class FiduciaTypeChecker(FiduciaListener):
    """Type checker for information flow control"""

    def __init__(self):
        self.errors = []
        self.warnings = []

        # List of PDs in a module
        self.protection_domains = {} # module_name -> set of pd_names

        # Global symbol table for memory regions (shared across all PDs)
        self.memory_regions = {}      # name -> SecurityLabel

        # Per-PD symbol tables for mappings and variables
        self.mappings = {}          # module_name -> {mapping_name -> SecurityLabel}
        self.variables = {}         # module_name -> {var_name -> SecurityLabel}

        # Current context
        self.current_module = None

    def enterModuleDecl(self, ctx):
        """Enter module scope"""
        self.current_module = ctx.ID().getText()
        self.protection_domains[self.current_module] = set()
        self.mappings[self.current_module] = {}
        self.variables[self.current_module] = {}

    def exitModuleDecl(self, ctx):
        """Exit module scope"""
        self.current_module = None

    def exitProtectionDomainDecl(self, ctx):
        pd_name = ctx.ID().getText()

        if self._naming_conflict(pd_name, ctx):
            return

        self.protection_domains[self.current_module].add(pd_name)

    def exitMemoryRegionDecl(self, ctx):
        """Track memory region security labels"""
        name = ctx.ID().getText()

        if self._naming_conflict(name, ctx):
            return

        self.memory_regions[name] = self._get_security_label(ctx)

    def exitMappingDecl(self, ctx):
        """Type check mapping assignments and track labels"""
        if not self.current_module:
            # Not inside a PD - skip
            return

        # Get mapping variable name and check for name collision
        mapping_name = ctx.ID(0).getText()
        if self._naming_conflict(mapping_name, ctx):
            return

        # Get mapping's declared label
        mapping_label = self._get_security_label(ctx)

        # Get memory region reference
        mr_name = ctx.memRegionRef.text

        if mr_name not in self.memory_regions:
            # Memory region not found - report error
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Undefined memory region reference: '{mr_name}'"
            )
            return

        mr_label = self.memory_regions[mr_name]

        # Type check: memory region label must flow to mapping label
        # Rule: mr_label ⊑ mapping_label
        if not self._flows_to(mr_label, mapping_label):
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Information flow violation: "
                f"Cannot map {mr_label.value} memory region '{mr_name}' "
                f"to {mapping_label.value} mapping '{mapping_name}'. "
                f"({mr_label.value} ⋢ {mapping_label.value})"
            )

        # Track mapping label in PD-scoped symbol table
        self.mappings[self.current_module][mapping_name] = mapping_label

    def exitFieldAccessStatement(self, ctx):
        """Type check field access assignments (e.g., uint_ptr x = mapping.vaddr)"""
        if not self.current_module:
            # Not inside a module - skip
            return

        # Get variable name and label
        var_name = ctx.ID(0).getText()

        # Check for name collision
        if self._naming_conflict(var_name, ctx):
            return

        var_label = self._get_security_label(ctx)

        # Get object reference (mapping or memory region)
        obj_ref = ctx.objRef.text
        field_name = ctx.fieldName.text

        # Determine source label based on field access
        if field_name == "vaddr" or field_name == "size":
            # Accessing mapping's vaddr or size - look in current module's mappings
            if obj_ref in self.mappings[self.current_module]:
                source_label = self.mappings[self.current_module][obj_ref]
            else:
                # Object not found - report error
                line = ctx.start.line
                col = ctx.start.column
                self.errors.append(
                    f"Line {line}:{col} - Undefined mapping reference: '{obj_ref}'"
                )
                return
        elif field_name == "phys_addr":
            # Accessing memory region's physical address
            if obj_ref in self.memory_regions:
               # physical address of a memory region is always considered a secret
               source_label = SecurityLabel.HIGH  
            else:
                # Object not found - report error
                line = ctx.start.line
                col = ctx.start.column
                self.errors.append(
                    f"Line {line}:{col} - Undefined memory region reference: '{obj_ref}'"
                )
                return
        else:
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Invalid field access: '{field_name}'"
            )
            return

        # Type check: source label must flow to variable label
        # Rule: source_label ⊑ var_label
        if not self._flows_to(source_label, var_label):
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Information flow violation: "
                f"Cannot assign {source_label.value} expression '{obj_ref}.{field_name}' "
                f"to {var_label.value} variable '{var_name}'. "
                f"({source_label.value} ⋢ {var_label.value})"
            )

        # Track variable label in module-scoped symbol table
        self.variables[self.current_module][var_name] = var_label
    
    def _naming_conflict(self, name, ctx):
        """Check for naming conflicts in current module scope"""

        # Memory regions are global - always check
        if name in self.memory_regions:
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Naming conflict: '{name}' already declared as a memory region"
            )
            return True

        # Only check module-specific symbols if inside a module
        if self.current_module is None:
            return False

        if name in self.protection_domains[self.current_module]:
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Naming conflict: '{name}' already declared as a protection domain"
            )
            return True
        elif name in self.mappings[self.current_module]:
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Naming conflict: '{name}' already declared as a mapping"
            )
            return True
        elif name in self.variables[self.current_module]:
            line = ctx.start.line
            col = ctx.start.column
            self.errors.append(
                f"Line {line}:{col} - Naming conflict: '{name}' already declared as a variable"
            )
            return True

        return False

    
    def _get_security_label(self, ctx):
        """Extract security label from context (default: LOW)"""
        if ctx.secLabel():
            label_text = ctx.secLabel().getText()
            return SecurityLabel.HIGH if label_text == "High" else SecurityLabel.LOW
        return SecurityLabel.LOW

    def _flows_to(self, from_label, to_label):
        """
        Check if information can flow from from_label to to_label.

        Lattice:
            High
             ↑
            Low

        Flow rules:
        - Low → Low: OK
        - Low → High: OK (upward flow)
        - High → High: OK
        - High → Low: ERROR (downward flow - leaks information)

        Returns:
            True if flow is allowed, False otherwise
        """
        # Low can flow to anything
        if from_label == SecurityLabel.LOW:
            return True

        # High can only flow to High
        if from_label == SecurityLabel.HIGH:
            return to_label == SecurityLabel.HIGH

        # Should not reach here
        return True

    def has_errors(self):
        """Check if any type errors were found"""
        return len(self.errors) > 0

    def has_warnings(self):
        """Check if any warnings were generated"""
        return len(self.warnings) > 0

    def print_errors(self):
        """Print all type errors"""
        for error in self.errors:
            print(f"Type Error: {error}", file=sys.stderr)

    def print_warnings(self):
        """Print all warnings"""
        for warning in self.warnings:
            print(f"Type Warning: {warning}", file=sys.stderr)


if __name__ == '__main__':
    sys.exit(1)  # This file is not meant to be run directly
