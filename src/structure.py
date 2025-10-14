#!/usr/bin/env python3
"""
Data structures for SDF (System Description Format) code generation.
These mirror the Rust structures in microkit/src/sdf.rs
"""

import xml.etree.ElementTree as ET
from xml.dom import minidom
from dataclasses import dataclass, field
from typing import List, Optional, Dict
from enum import Enum


class PageSize(Enum):
    """Page sizes supported by seL4"""
    SMALL = 0x1000      # 4KiB
    LARGE = 0x200000    # 2MiB


class Permission(Enum):
    """Memory access permissions"""
    R = "r"
    RW = "rw"
    RX = "rx"
    RWX = "rwx"
    X = "x"
    WX = "wx"

class SecurityLabel(Enum):
    """Security labels for information flow"""
    HIGH = "High"
    LOW = "Low"


@dataclass
class MemoryRegion:
    """SDF Memory Region"""
    name: str
    page_count: int
    page_size: PageSize = PageSize.SMALL
    phys_addr: Optional[int] = None # it should be allocated by the kernel when not given by user
    security_level: SecurityLabel = SecurityLabel.LOW
    # kind: MemoryRegionKind = MemoryRegionKind.stack?

    @property
    def size(self) -> int:
        """Total size in bytes"""
        return self.page_count * self.page_size.value
    
    def to_xml(self) -> ET.Element:
        """Generate <memory_region> XML element"""
        elem = ET.Element("memory_region")
        elem.set("name", self.name)
        elem.set("size", hex(self.size))

        # Only include page_size if it's not the default (SMALL/4KB)
        if self.page_size != PageSize.SMALL:
            elem.set("page_size", hex(self.page_size.value))

        # Only include phys_addr if specified
        if self.phys_addr is not None:
            elem.set("phys_addr", hex(self.phys_addr))

        return elem

class VarKind(Enum):
    """Kind of variable for setvar"""
    VADDR = "vaddr"
    SIZE = "size"
    PADDR = "paddr"

@dataclass
class SetVar:
    """Represents a setvar entry"""
    symbol: str       # Symbol name in ELF (e.g., "output_buffer_vaddr")
    mr: str           # Memory region or mapping name (e.g., "output_buffer")
    kind: VarKind     # Type of setvar (VADDR, SIZE, or PADDR)

@dataclass
class Mapping:
    """SDF Map (memory mapping within a protection domain)"""
    mr: MemoryRegion
    vaddr: int  # Virtual address
    perms: Permission
    cached: bool = True
    security_level: SecurityLabel = SecurityLabel.LOW

    def to_xml(self, setvar_vaddr: Optional[str] = None, setvar_size: Optional[str] = None) -> ET.Element:
        """Generate <map> XML element

        Args:
            setvar_vaddr: Optional symbol name for vaddr setvar
            setvar_size: Optional symbol name for size setvar
        """
        elem = ET.Element("map")

        # Get the memory region name
        mr_name = self.mr.name if isinstance(self.mr, MemoryRegion) else str(self.mr)

        elem.set("mr", mr_name)
        elem.set("vaddr", hex(self.vaddr))
        elem.set("perms", self.perms.value)
        elem.set("cached", 'true' if self.cached else 'false')

        # Add setvar attributes if present
        if setvar_vaddr:
            elem.set("setvar_vaddr", setvar_vaddr)
        if setvar_size:
            elem.set("setvar_size", setvar_size)

        return elem

class IrqTrigger(Enum):
    """IRQ trigger type"""
    EDGE = "edge"
    LEVEL = "level"

@dataclass
class Irq:
    """SDF IRQ"""
    irq: int  # Hardware interrupt number
    id: int   # Channel ID in ELF
    trigger: IrqTrigger = IrqTrigger.LEVEL

    def to_xml(self) -> ET.Element:
        """Generate <irq> XML element"""
        elem = ET.Element("irq")
        elem.set("irq", str(self.irq))
        elem.set("id", str(self.id))

        # Only include trigger if non-default (LEVEL)
        if self.trigger != IrqTrigger.LEVEL:
            elem.set("trigger", self.trigger.value)

        return elem
    

@dataclass
class ChannelEnd:
    """One end of a channel"""
    pd: str  # Protection domain name
    id: int  # Channel ID (0-62)
    pp: bool = False  # Protected procedure

    def to_xml(self) -> ET.Element:
        """Generate <end> XML element"""
        elem = ET.Element("end")
        elem.set("pd", self.pd)
        elem.set("id", str(self.id))

        if self.pp:
            elem.set("pp", "true")
            
        return elem


@dataclass
class Channel:
    """SDF Channel (communication between protection domains)"""
    end_a: ChannelEnd
    end_b: ChannelEnd

    def to_xml(self) -> ET.Element:
        """Generate <channel> XML element"""
        elem = ET.Element("channel")

        # End A
        end_a = self.end_a.to_xml()
        elem.append(end_a)

        # End B
        end_b = self.end_b.to_xml()
        elem.append(end_b)

        return elem


@dataclass
class ProtectionDomain:
    """SDF Protection Domain"""
    name: str
    priority: int  # 0-254
    program_image: str  # Path to ELF file
    budget: int = 1000  # microseconds
    period: int = 1000  # microseconds
    # passive: bool = False
    stack_size: int = 4096  # 4KiB default
    # smc: bool = False
    maps: List[Mapping] = field(default_factory=list)
    irqs: List[Irq] = field(default_factory=list)
    setvars: List[SetVar] = field(default_factory=list)
    # child_pds: List['ProtectionDomain'] = field(default_factory=list)

    def max_vaddr(self, user_top: int) -> int:
        """
        Calculate maximum virtual address for mappings in this PD.

        For simplicity and consistency, the stack of each PD occupies the
        highest possible virtual memory region. That means that the highest
        possible address for a user to be able to create a mapping at is
        below the stack region.

        Reference: https://github.com/seL4/microkit/blob/d2448bee43cb1b4a2d859f19718ed2582107b835/tool/microkit/src/sel4.rs#L122

        Args:
            user_top: Top of user virtual address space for this PD's priority

        Returns:
            Maximum virtual address where mappings can be placed (user_top - stack_size)
        """
        return user_top - self.stack_size
    
    def to_xml(self, memory_regions: dict) -> ET.Element:
        """Generate <protection_domain> XML element"""
        elem = ET.Element("protection_domain")
        elem.set("name", self.name)
        elem.set("priority", str(self.priority))

        # Only include budget if non-default
        if self.budget != 1000:
            elem.set("budget", str(self.budget))

        # Only include period if non-default
        if self.period != 1000:
            elem.set("period", str(self.period))

        # Only include stack_size if non-default
        if self.stack_size != 4096:
            elem.set("stack_size", hex(self.stack_size))

        # Add program_image child element
        program_elem = ET.SubElement(elem, "program_image")
        program_elem.set("path", self.program_image)

        # Build setvar lookup by mr and kind
        vars_by_mr = {}  # mr -> {kind -> symbol}
        for var in self.setvars:
            if var.mr not in vars_by_mr:
                vars_by_mr[var.mr] = {}
            vars_by_mr[var.mr][var.kind] = var.symbol

        # Add map children with setvar attributes
        for mapping in self.maps:
            # Look up setvar_vaddr and setvar_size for this mapping
            mr_name = mapping.mr.name if isinstance(mapping.mr, MemoryRegion) else str(mapping.mr)
            setvar_vaddr = None
            setvar_size = None
            if mr_name in vars_by_mr:
                setvar_vaddr = vars_by_mr[mr_name].get(VarKind.VADDR)
                setvar_size = vars_by_mr[mr_name].get(VarKind.SIZE)

            elem.append(mapping.to_xml(setvar_vaddr=setvar_vaddr, setvar_size=setvar_size))

        # Add irq children
        for irq in self.irqs:
            elem.append(irq.to_xml())

        # Add setvar children (only for PADDR kind)
        for var in self.setvars:
            if var.kind == VarKind.PADDR:
                setvar_elem = ET.SubElement(elem, "setvar")
                setvar_elem.set("symbol", var.symbol)
                setvar_elem.set("region_paddr", var.mr)

        return elem

@dataclass
class System:
    """A MicroKit System"""
    memory_regions: List[MemoryRegion] = field(default_factory=list)
    protection_domains: List[ProtectionDomain] = field(default_factory=list)
    channels: List[Channel] = field(default_factory=list)

    def to_xml(self) -> ET.Element:
        """Generate complete SDF XML from System"""
        root = ET.Element("system")

        # Build memory regions dict for lookup
        memory_regions = {mr.name: mr for mr in self.memory_regions}

        # Add memory regions
        for mr in self.memory_regions:
            root.append(mr.to_xml())

        # Add protection domains
        for pd in self.protection_domains:
            root.append(pd.to_xml(memory_regions))

        # Add channels
        for channel in self.channels:
            root.append(channel.to_xml())

        return root