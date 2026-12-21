//! System definition

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use crate::{
    foreign_new::{clang::ClangReader, reader::Reader},
    rtyast_new::{
        builtin::ConstVal,
        channel::{build_channel, ChannelTy, ChannelValue},
        memory_region::{MemoryRegionTy, MemoryRegionValue},
        protection_domain::{build_protection_domain, ProtectionDomainValue},
        structs::{StructField, StructTy},
    },
    tyast::RawAst,
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
        typ::{self, InferTy},
    },
};

pub struct System {
    pub system: Option<Rc<[String]>>,
    pub scope: Rc<RefCell<Scope>>,
}

/// Builds rtyast_new System from tyast.
pub fn build(ast: RawAst, directory: PathBuf) -> System {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: None,
        clang_reader: Some(Rc::new(ClangReader::initialise(directory))),
    }));
    for st in &ast.system.structs {
        let mut scope = scope_ref.borrow_mut();
        let mut fields = vec![];
        for sf in &st.fields {
            let field = StructField {
                name: sf.name.clone(),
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

    for cd in &ast.system.consts {
        let mut scope = scope_ref.borrow_mut();
        let ty = scope.get_type(typ::Typ::Unknown(InferTy::Unknown)).unwrap();
        // TODO: CORRECT VALUE
        scope
            .values
            .insert(cd.name.clone(), (Some(Value::Const(ConstVal::Lit)), ty));
    }

    for mr in &ast.system.memory_regions {
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(
            mr.name.clone(),
            (
                Some(Value::MemoryRegion(MemoryRegionValue {
                    phys_addr: mr.phys_addr.map(|a| a.0).clone(),
                })),
                Rc::new(RefCell::new(Typ::MemoryRegion(MemoryRegionTy {
                    security_label: mr.security_label.into(),
                    size: mr.size.0,
                    page_size: mr.page_size as u64,
                }))),
            ),
        );
    }

    for (i, pd) in ast.system.protection_domains.iter().enumerate() {
        let protection_domain =
            build_protection_domain(pd, ast.programs.get(i).unwrap(), scope_ref.clone());
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(pd.name.clone(), protection_domain);
    }

    for channel in &ast.system.channels {
        let built_channel = build_channel(channel, scope_ref.clone());
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(channel.name.clone(), built_channel);
    }

    let system = match ast.system.system {
        Some(s) => Some(s.pds.iter().map(|a| a.0.clone()).collect()),
        None => None,
    };

    System {
        system,
        scope: scope_ref.clone(),
    }
}
