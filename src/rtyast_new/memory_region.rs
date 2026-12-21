//! Type and value definitions for memory regions.

use crate::rtyast_new::infoflow::SecurityLabel;

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct MemoryRegionTy {
    pub security_label: SecurityLabel,
    pub size: u64,
    pub page_size: u64,
}

#[derive(Debug, Clone)]
pub struct MemoryRegionValue {
    pub phys_addr: Option<u64>,
}
