#!/usr/bin/env python3
"""
Fiducia lowering pass.
Walks the Fiducia AST and lowers it to System data structure.
"""

import sys
import os

# Add build directory to path for generated parser files
sys.path.insert(0, os.path.join(os.path.dirname(__file__), '..', 'build'))

from antlr4 import *
from FiduciaLexer import FiduciaLexer
from FiduciaParser import FiduciaParser
from FiduciaListener import FiduciaListener
from structure import (
    System, ProtectionDomain, MemoryRegion, Mapping, Channel,
    ChannelEnd, Irq, PageSize, Permission, SecurityLabel, SetVar, VarKind
)
from allocator import SystemVAddrAllocator, ChannelIdAllocator


class FiduciaLowering(FiduciaListener):
    """Lower Fiducia AST to System data structure"""

    def __init__(self):
        self.system = System()
        self.memory_regions = {}  # name -> MemoryRegion
        self.protection_domains = {}  # name -> ProtectionDomain
        self.module_pds = {}  # module_name -> {pd_var_name -> pd_name}
        self.current_module = None
        self.current_pd = None
        self.vaddr_allocator = SystemVAddrAllocator()  # Virtual address allocator
        self.channel_id_allocator = ChannelIdAllocator()  # Channel ID allocator
        self.pd_mapping_vars = {}  # pd_name -> {mapping_var_name -> mr_name}

    def exitMemoryRegionDecl(self, ctx):
        """Extract memory region declaration"""
        # Get security label
        sec_label = SecurityLabel.LOW  # default
        if ctx.secLabel():
            label_text = ctx.secLabel().getText()
            sec_label = SecurityLabel.HIGH if label_text == "High" else SecurityLabel.LOW

        # Get name
        name = ctx.ID().getText()

        # Get page_count
        page_count = int(ctx.pageCount.text.replace('_', ''))

        # Get page_size (optional)
        page_size = PageSize.SMALL  # default
        if ctx.pageSize and ctx.pageSize.text:
            page_size_val = int(ctx.pageSize.text.replace('0x', '').replace('_', ''), 16)
            page_size = PageSize.LARGE if page_size_val == 0x200000 else PageSize.SMALL

        # Get phys_addr (optional)
        phys_addr = None
        if ctx.physAddr:
            phys_addr = int(ctx.physAddr.text.replace('0x', '').replace('_', ''), 16)

        # Create memory region
        mr = MemoryRegion(
            name=name,
            page_count=page_count,
            page_size=page_size,
            phys_addr=phys_addr,
            security_level=sec_label
        )

        self.memory_regions[name] = mr
        self.system.memory_regions.append(mr)

    def enterModuleDecl(self, ctx):
        """Enter module scope"""
        self.current_module = ctx.ID().getText()
        if self.current_module not in self.module_pds:
            self.module_pds[self.current_module] = {}

    def exitModuleDecl(self, ctx):
        """Exit module scope"""
        self.current_module = None

    def exitProtectionDomainDecl(self, ctx):
        """Extract protection domain declaration"""
        # Get PD variable name
        pd_var_name = ctx.ID().getText()

        # Get priority
        priority = int(ctx.priority.text.replace('_', ''))

        # Get program image path
        program_image = ctx.programPath.text.strip('"')

        # Get budget (optional, default 1000)
        budget = 1000
        if ctx.budget:
            budget = int(ctx.budget.text.replace('_', ''))

        # Get period (optional, default to budget)
        period = budget
        if ctx.period:
            period = int(ctx.period.text.replace('_', ''))

        # Create protection domain
        # Use the variable name as the PD name for now
        pd = ProtectionDomain(
            name=pd_var_name,
            priority=priority,
            program_image=program_image,
            budget=budget,
            period=period
        )

        self.protection_domains[pd_var_name] = pd
        self.system.protection_domains.append(pd)
        self.current_pd = pd

        # Track module -> pd_var mapping
        if self.current_module:
            self.module_pds[self.current_module][pd_var_name] = pd_var_name

    def exitMappingDecl(self, ctx):
        """Extract mapping declaration"""
        if not self.current_pd:
            return

        # Get mapping variable name (first ID)
        mapping_var_name = ctx.ID(0).getText()

        # Get memory region reference
        mr_name = ctx.memRegionRef.text
        if mr_name not in self.memory_regions:
            print(f"Warning: Memory region '{mr_name}' not found", file=sys.stderr)
            return

        mr = self.memory_regions[mr_name]

        # Track mapping variable -> memory region mapping for this PD
        pd_name = self.current_pd.name
        if pd_name not in self.pd_mapping_vars:
            self.pd_mapping_vars[pd_name] = {}
        self.pd_mapping_vars[pd_name][mapping_var_name] = mr_name

        # Get permission
        perm_str = ctx.permission.text.strip('"')
        try:
            perm = Permission[perm_str.upper()]
        except KeyError:
            perm = Permission.RW  # default

        # Get cached (optional, default true)
        cached = True
        if ctx.cached:
            cached = ctx.cached.getText() == 'true'

        # Allocate virtual address using allocator
        vaddr = self.vaddr_allocator.allocate_for_pd(
            pd_name=self.current_pd.name,
            priority=self.current_pd.priority,
            size=mr.size,
            alignment=mr.page_size.value,
            stack_size=self.current_pd.stack_size
        )

        if vaddr is None:
            print(f"Error: Failed to allocate vaddr for mapping {mr_name} in {self.current_pd.name}", file=sys.stderr)
            return

        # Get security label (optional)
        sec_label = None
        if ctx.secLabel():
            label_text = ctx.secLabel().getText()
            sec_label = SecurityLabel.HIGH if label_text == "High" else SecurityLabel.LOW

        # Create map
        map_entry = Mapping(
            mr=mr_name,
            vaddr=vaddr,
            perms=perm,
            cached=cached,
            security_level=sec_label
        )

        self.current_pd.maps.append(map_entry)

    def exitMapStatement(self, ctx):
        """Extract map statement (without variable assignment)"""
        if not self.current_pd:
            return

        # Get memory region reference
        mr_name = ctx.memRegionRef.text
        if mr_name not in self.memory_regions:
            print(f"Warning: Memory region '{mr_name}' not found", file=sys.stderr)
            return

        mr = self.memory_regions[mr_name]

        # Get permission
        perm_str = ctx.permission.text.strip('"')
        try:
            perm = Permission[perm_str.upper()]
        except KeyError:
            perm = Permission.RW  # default

        # Get cached (optional, default true)
        cached = True
        if ctx.cached:
            cached = ctx.cached.getText() == 'true'

        # Allocate virtual address using allocator
        vaddr = self.vaddr_allocator.allocate_for_pd(
            pd_name=self.current_pd.name,
            priority=self.current_pd.priority,
            size=mr.size,
            alignment=mr.page_size.value,
            stack_size=self.current_pd.stack_size
        )

        if vaddr is None:
            print(f"Error: Failed to allocate vaddr for mapping {mr_name} in {self.current_pd.name}", file=sys.stderr)
            return

        # Create map
        map_entry = Mapping(
            mr=mr_name,
            vaddr=vaddr,
            perms=perm,
            cached=cached
        )

        self.current_pd.maps.append(map_entry)

    def exitIrqStatement(self, ctx):
        """Extract IRQ statement"""
        if not self.current_pd:
            return

        # Get IRQ number
        irq_num = int(ctx.irqNum.text.replace('_', ''))

        # Allocate channel ID for this PD
        channel_id = self.channel_id_allocator.allocate_for_pd(self.current_pd.name)

        if channel_id is None:
            print(f"Error: PD '{self.current_pd.name}' exceeded maximum channel ID (62)", file=sys.stderr)
            return

        # Create IRQ
        irq = Irq(irq=irq_num, id=channel_id)
        self.current_pd.irqs.append(irq)

    def exitSetvarStatement(self, ctx):
        """Extract setvar statement"""
        if not self.current_pd:
            return

        # Get symbol name (variable name - first ID)
        symbol = ctx.ID(0).getText()

        # Get memory region reference
        mr_name = ctx.memRegionRef.text
        if mr_name not in self.memory_regions:
            print(f"Warning: Memory region '{mr_name}' not found", file=sys.stderr)
            return

        mr = self.memory_regions[mr_name]

        # Get valuetype parameter
        valuetype_str = ctx.valuetype.text.strip('"')

        # Convert to SetVarKind
        try:
            kind = SetVarKind(valuetype_str)
        except ValueError:
            print(f"Warning: Invalid setvar valuetype '{valuetype_str}'", file=sys.stderr)
            return

        # Create setvar
        setvar = SetVar(symbol=symbol, mr=mr_name, kind=kind)
        self.current_pd.setvars.append(setvar)

    def exitFieldAccessStatement(self, ctx):
        """Handle field access statement (mapping.vaddr, mr.phys_addr)

        Examples:
        - uint_ptr ring_buffer_vaddr = ring_buffer.vaddr;
        - uint_ptr ring_buffer_paddr = ring_buffer_outer.phys_addr;
        """
        if not self.current_pd:
            return

        # Get symbol name (variable being assigned to)
        symbol = ctx.ID(0).getText()

        # Get object reference and field name
        obj_ref = ctx.objRef.text
        field_name = ctx.fieldName.text

        pd_name = self.current_pd.name

        # Determine VarKind and memory region based on field name
        match field_name:
            case "vaddr":
                kind = VarKind.VADDR
                # For vaddr, obj_ref should be a mapping variable name
                # Look up the memory region this mapping uses
                if pd_name in self.pd_mapping_vars and obj_ref in self.pd_mapping_vars[pd_name]:
                    mr_name = self.pd_mapping_vars[pd_name][obj_ref]
                else:
                    print(f"Warning: Mapping variable '{obj_ref}' not found in PD '{pd_name}'", file=sys.stderr)
                    return
            case "phys_addr":
                kind = VarKind.PADDR
                # For phys_addr, obj_ref is the memory region name directly
                mr_name = obj_ref
            case "size":
                kind = VarKind.SIZE
                # For size, obj_ref could be mapping or memory region
                # Try mapping first, then memory region
                if pd_name in self.pd_mapping_vars and obj_ref in self.pd_mapping_vars[pd_name]:
                    mr_name = self.pd_mapping_vars[pd_name][obj_ref]
                else:
                    mr_name = obj_ref
            case _:
                print(f"Warning: Unknown field name '{field_name}' in setvar", file=sys.stderr)
                return

        # Create setvar entry
        setvar = SetVar(symbol=symbol, mr=mr_name, kind=kind)
        self.current_pd.setvars.append(setvar)

    def exitAsyncChannelDecl(self, ctx):
        """Extract async channel declaration"""
        # Get endpoints: Module.pdVariable
        end_a_module = ctx.pdEndpoint(0).moduleId.text
        end_a_pd_var = ctx.pdEndpoint(0).pdId.text
        end_b_module = ctx.pdEndpoint(1).moduleId.text
        end_b_pd_var = ctx.pdEndpoint(1).pdId.text

        # Look up actual PD names from module->pd mapping
        end_a_pd = None
        if end_a_module in self.module_pds and end_a_pd_var in self.module_pds[end_a_module]:
            end_a_pd = self.module_pds[end_a_module][end_a_pd_var]
        else:
            # Fallback: try to find PD directly
            end_a_pd = end_a_pd_var if end_a_pd_var in self.protection_domains else None

        end_b_pd = None
        if end_b_module in self.module_pds and end_b_pd_var in self.module_pds[end_b_module]:
            end_b_pd = self.module_pds[end_b_module][end_b_pd_var]
        else:
            # Fallback: try to find PD directly
            end_b_pd = end_b_pd_var if end_b_pd_var in self.protection_domains else None

        if not end_a_pd or not end_b_pd:
            print(f"Warning: Could not resolve channel endpoints {end_a_module}.{end_a_pd_var} <-> {end_b_module}.{end_b_pd_var}", file=sys.stderr)
            return

        # Allocate channel IDs for each PD
        id_a = self.channel_id_allocator.allocate_for_pd(end_a_pd)
        id_b = self.channel_id_allocator.allocate_for_pd(end_b_pd)

        if id_a is None:
            print(f"Error: PD '{end_a_pd}' exceeded maximum channel ID (62)", file=sys.stderr)
            return

        if id_b is None:
            print(f"Error: PD '{end_b_pd}' exceeded maximum channel ID (62)", file=sys.stderr)
            return

        # Create channel
        channel = Channel(
            end_a=ChannelEnd(pd=end_a_pd, id=id_a),
            end_b=ChannelEnd(pd=end_b_pd, id=id_b)
        )

        self.system.channels.append(channel)


def lower_ast_to_system(tree):
    """
    Lower a Fiducia AST to System data structure.

    Args:
        tree: Parse tree from parse_to_ast()

    Returns:
        System data structure
    """
    # Walk the tree and lower to System
    lowering = FiduciaLowering()
    walker = ParseTreeWalker()
    walker.walk(lowering, tree)

    return lowering.system

if __name__ == '__main__':
    sys.exit(1) # This file is not meant to be run directly
