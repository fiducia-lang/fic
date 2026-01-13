//! Core data structures for Fiducia compiler
//!
//! This module defines the internal representation (IR) of Fiducia systems,
//! mirroring the seL4 Microkit system description format.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Page sizes supported by seL4
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageSize {
    Small = 0x1000,   // 4KiB
    Large = 0x200000, // 2MiB
}

impl PageSize {
    pub fn from_hex(value: u64) -> Result<Self, String> {
        match value {
            0x1000 => Ok(PageSize::Small),
            0x200000 => Ok(PageSize::Large),
            _ => Err(format!("Invalid page size: {:#x}", value)),
        }
    }

    pub fn value(&self) -> u64 {
        *self as u64
    }
}

impl Default for PageSize {
    fn default() -> Self {
        PageSize::Small
    }
}

/// Memory access permissions
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    R,
    RW,
    RX,
    RWX,
    X,
    WX,
}

impl Permission {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "r" => Ok(Permission::R),
            "rw" => Ok(Permission::RW),
            "rx" => Ok(Permission::RX),
            "rwx" => Ok(Permission::RWX),
            "x" => Ok(Permission::X),
            "wx" => Ok(Permission::WX),
            _ => Err(format!("Invalid permission: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::R => "r",
            Permission::RW => "rw",
            Permission::RX => "rx",
            Permission::RWX => "rwx",
            Permission::X => "x",
            Permission::WX => "wx",
        }
    }
}

/// Security labels for information flow control
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecurityLabel {
    Low,
    High,
}

impl SecurityLabel {
    /// Check if information can flow from self to target
    /// Low → Low: OK, Low → High: OK (upward flow is safe)
    /// High → High: OK, High → Low: ERROR (information leak)
    pub fn flows_to(&self, target: &SecurityLabel) -> bool {
        match (self, target) {
            (SecurityLabel::Low, _) => true,
            (SecurityLabel::High, SecurityLabel::High) => true,
            (SecurityLabel::High, SecurityLabel::Low) => false,
        }
    }
}

impl Default for SecurityLabel {
    fn default() -> Self {
        SecurityLabel::Low
    }
}

impl fmt::Display for SecurityLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecurityLabel::Low => write!(f, "Low"),
            SecurityLabel::High => write!(f, "High"),
        }
    }
}

/// IRQ trigger type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IrqTrigger {
    Edge,
    Level,
}

impl Default for IrqTrigger {
    fn default() -> Self {
        IrqTrigger::Level
    }
}

/// Variable kind for setvar entries
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VarKind {
    VAddr,
    Size,
    PAddr,
}

impl VarKind {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "vaddr" => Ok(VarKind::VAddr),
            "size" => Ok(VarKind::Size),
            "paddr" => Ok(VarKind::PAddr),
            _ => Err(format!("Invalid var kind: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            VarKind::VAddr => "vaddr",
            VarKind::Size => "size",
            VarKind::PAddr => "paddr",
        }
    }
}

/// Memory Region
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryRegion {
    pub name: String,
    pub page_count: u64,
    pub page_size: PageSize,
    pub phys_addr: Option<u64>,
    pub security_level: SecurityLabel,
}

impl MemoryRegion {
    pub fn new(
        name: String,
        page_count: u64,
        page_size: PageSize,
        phys_addr: Option<u64>,
        security_level: SecurityLabel,
    ) -> Self {
        Self {
            name,
            page_count,
            page_size,
            phys_addr,
            security_level,
        }
    }

    /// Calculate total size in bytes
    pub fn size(&self) -> u64 {
        self.page_count * self.page_size.value()
    }
}

/// Mapping (memory mapping within a protection domain)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mapping {
    pub mr: String, // Memory region name (reference)
    pub vaddr: u64,
    pub perms: Permission,
    pub cached: bool,
    pub security_level: Option<SecurityLabel>,
}

/// IRQ
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Irq {
    pub irq: u32,
    pub id: u32,
    pub trigger: IrqTrigger,
}

/// SetVar - kernel-filled variable
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetVar {
    pub symbol: String,
    pub mr: String, // Memory region reference
    pub kind: VarKind,
}

/// Channel End
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelEnd {
    pub pd: String,
    pub id: u32,
    pub pp: bool, // Protected procedure
}

/// Channel (inter-PD communication)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub end_a: ChannelEnd,
    pub end_b: ChannelEnd,
}

/// Protection Domain
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtectionDomain {
    pub name: String,
    pub priority: u32,
    pub program_image: String,
    pub budget: u32,
    pub period: u32,
    pub stack_size: u64,
    pub maps: Vec<Mapping>,
    pub irqs: Vec<Irq>,
    pub setvars: Vec<SetVar>,
}

impl ProtectionDomain {
    pub fn new(
        name: String,
        priority: u32,
        program_image: String,
        budget: u32,
        period: u32,
    ) -> Self {
        Self {
            name,
            priority,
            program_image,
            budget,
            period,
            stack_size: 4096, // Default 4KB
            maps: Vec::new(),
            irqs: Vec::new(),
            setvars: Vec::new(),
        }
    }

    /// Calculate max virtual address for mappings (user_top - stack_size)
    pub fn max_vaddr(&self, user_top: u64) -> u64 {
        user_top - self.stack_size
    }
}

/// System (top-level structure)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct System {
    pub memory_regions: Vec<MemoryRegion>,
    pub protection_domains: Vec<ProtectionDomain>,
    pub channels: Vec<Channel>,
}

impl System {
    pub fn new() -> Self {
        Self {
            memory_regions: Vec::new(),
            protection_domains: Vec::new(),
            channels: Vec::new(),
        }
    }
}

impl Default for System {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_page_size_value() {
        assert_eq!(PageSize::Small.value(), 0x1000);
        assert_eq!(PageSize::Large.value(), 0x200000);
    }

    #[test]
    fn test_page_size_from_hex() {
        assert_eq!(PageSize::from_hex(0x1000).unwrap(), PageSize::Small);
        assert_eq!(PageSize::from_hex(0x200000).unwrap(), PageSize::Large);
        assert!(PageSize::from_hex(0x2000).is_err());
    }

    #[test]
    fn test_permission_from_str() {
        assert_eq!(Permission::from_str("r").unwrap(), Permission::R);
        assert_eq!(Permission::from_str("RW").unwrap(), Permission::RW);
        assert_eq!(Permission::from_str("rx").unwrap(), Permission::RX);
        assert!(Permission::from_str("invalid").is_err());
    }

    #[test]
    fn test_security_label_flows_to() {
        // Low → Low: OK
        assert!(SecurityLabel::Low.flows_to(&SecurityLabel::Low));
        // Low → High: OK (upward flow)
        assert!(SecurityLabel::Low.flows_to(&SecurityLabel::High));
        // High → High: OK
        assert!(SecurityLabel::High.flows_to(&SecurityLabel::High));
        // High → Low: ERROR (information leak)
        assert!(!SecurityLabel::High.flows_to(&SecurityLabel::Low));
    }

    #[test]
    fn test_memory_region_size() {
        let mr = MemoryRegion::new(
            "test".to_string(),
            10,
            PageSize::Small,
            None,
            SecurityLabel::Low,
        );
        assert_eq!(mr.size(), 10 * 0x1000);

        let mr_large = MemoryRegion::new(
            "test2".to_string(),
            5,
            PageSize::Large,
            None,
            SecurityLabel::High,
        );
        assert_eq!(mr_large.size(), 5 * 0x200000);
    }

    #[test]
    fn test_protection_domain_max_vaddr() {
        let pd = ProtectionDomain::new(
            "test".to_string(),
            100,
            "test.elf".to_string(),
            1000,
            1000,
        );
        const USER_TOP: u64 = 0x80000000;
        assert_eq!(pd.max_vaddr(USER_TOP), USER_TOP - 4096);
    }
}
