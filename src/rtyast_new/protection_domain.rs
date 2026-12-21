//! Type and value definitions for protection domains.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{
    rtyast_new::{
        event::build_event, import::build_import, memory_mapping::build_mapping,
        process::build_process,
    },
    tyast::{Program, ProtectionDomainDecl},
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Debug, Clone)]
pub struct ProtectionDomainValue {
    pub priority: u8,
    pub irq: Option<u16>,
    pub budget: u32,
    pub period: u32,
    pub scope: Rc<RefCell<Scope>>,
}

pub fn build_protection_domain(
    pd: &ProtectionDomainDecl,
    program: &Program,
    parent: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
        clang_reader: None,
    }));

    for vd in &program.vars {
        let mut scope = scope_ref.borrow_mut();
        let var_type = scope.get_type(vd.type_name.clone()).unwrap();
        scope.values.insert(vd.var_name.clone(), (None, var_type));
    }

    // TODO: FIX TYPE
    for import in &program.imports {
        let built_import = build_import(import, scope_ref.clone());
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(import.alias.clone(), built_import);
    }

    for mapping in &program.mappings {
        let built_mapping = build_mapping(mapping);
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(mapping.name.clone(), built_mapping);
    }

    for evt in &program.events {
        let event = build_event(evt, scope_ref.clone());
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(evt.name.clone(), event);
    }

    for process in &program.processes {
        let built_process = build_process(process, scope_ref.clone());
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(process.name.clone(), built_process);
    }
    (
        Some(Value::ProtectionDomain(ProtectionDomainValue {
            priority: pd.priority,
            irq: pd.irq,
            budget: pd.budget,
            period: pd.period,
            scope: scope_ref.clone(),
        })),
        Rc::new(RefCell::new(Typ::ProtectionDomain)), // TODO: ADD DEFAULT PROTECTIONDOMAIN TYPE REF
    )
}
