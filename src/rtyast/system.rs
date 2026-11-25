//! `.fis` system description AST nodes: the [`System`] and its memory
//! regions, protection domains, and system composition.

use std::cell::RefCell;
use std::collections::HashMap;

use std::rc::Rc;

use crate::tyast;
use crate::typ::rtyp::{ChannelTy, MemoryRegionTy, StructField, StructTy, Typ};
use crate::typ::scope::{
    ChannelValue, ConstVal, MemoryRegionValue, ProtectionDomainValue, Scope, Value,
};
use crate::typ::typ::{self};

/// A parsed `.fis` system description.
///
/// Produced by [`crate::parser::parse_system`].
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.protection_domains.len(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct System {
    pub system: Option<Rc<[String]>>,
    pub scope: Scope,
}

impl From<tyast::System> for System {
    fn from(value: tyast::System) -> Self {
        let mut scope = Scope {
            values: HashMap::new(),
            typ: HashMap::new(),
            parent: None,
        };
        for st in &value.structs {
            let mut fields = vec![];
            for sf in &st.fields {
                let field = StructField {
                    name: Rc::from(sf.name.clone()),
                    ty: scope.get_type(sf.ty.clone()).unwrap(),
                };
                fields.push(field);
            }
            scope.typ.insert(
                typ::Typ::NamedType(Rc::from(st.name.clone())),
                Rc::new(RefCell::new(Typ::Struct(StructTy {
                    fields: fields.into(),
                }))),
            );
        }

        for cd in &value.consts {
            // TODO: CORRECT TYPE
            scope.values.insert(
                cd.name.clone(),
                (
                    Some(Value::Const(ConstVal::Lit)),
                    Rc::new(RefCell::new(Typ::Void)),
                ),
            );
        }

        for mr in &value.memory_regions {
            scope.values.insert(
                mr.name.clone(),
                (
                    Some(Value::Const(ConstVal::MemoryRegion(MemoryRegionValue {
                        phys_addr: mr.phys_addr.map(|a| a.0).clone(),
                    }))),
                    Rc::new(RefCell::new(Typ::MemoryRegion(MemoryRegionTy {
                        security_label: mr.security_label.into(),
                        size: mr.size.0,
                        page_size: mr.page_size as u64,
                    }))),
                ),
            );
        }

        for pd in &value.protection_domains {
            // TODO: FIX TYPE
            scope.values.insert(
                pd.name.clone(),
                (
                    Some(Value::Const(ConstVal::ProtectionDomain(
                        ProtectionDomainValue {
                            priority: pd.priority,
                            irq: pd.irq,
                            budget: pd.budget,
                            period: pd.period,
                        },
                    ))),
                    Rc::new(RefCell::new(Typ::ProtectionDomain)),
                ),
            );
        }

        for channel in &value.channels {
            // TODO: FIX TYPES
            scope.values.insert(
                channel.name.clone(),
                (
                    Some(Value::Const(ConstVal::Channel(ChannelValue {
                        sender: channel.sender.clone(),
                        receiver: channel.receiver.clone(),
                        buffer: channel.buffer.clone().map(|a| a.region.clone()),
                    }))),
                    Rc::new(RefCell::new(Typ::Channel(ChannelTy {
                        kind: channel.kind.into(),
                        payload_typ: channel.payload.clone().map(|a| scope.get_type(a).unwrap()),
                    }))),
                ),
            );
        }

        let system = match value.system {
            Some(s) => Some(s.pds.iter().map(|a| a.0.clone()).collect()),
            None => None,
        };

        System { system, scope }
    }
}
