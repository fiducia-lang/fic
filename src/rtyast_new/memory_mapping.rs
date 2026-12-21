//! Type and value definitions for memory mappings.

use std::{cell::RefCell, rc::Rc};

use crate::{
    rtyast_new::infoflow::SecurityLabel,
    tyast::MappingDecl,
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct MappingTy {
    pub security_label: SecurityLabel,
    pub perms: u8,
}

#[derive(Debug, Clone)]
pub struct MappingValue {
    pub mem_region: String,
    pub vaddr: Option<u64>,
    pub cached: bool,
}

pub fn build_mapping(mapping: &MappingDecl) -> (Option<Value>, Rc<RefCell<Typ>>) {
    (
        Some(Value::Mapping(MappingValue {
            mem_region: mapping.mem_region.clone(),
            vaddr: mapping.vaddr.clone().map(|a| a.0),
            cached: mapping.cached,
        })),
        Rc::new(RefCell::new(Typ::Mapping(MappingTy {
            security_label: mapping.security_label.into(),
            perms: mapping.perms.into(),
        }))),
    )
}
