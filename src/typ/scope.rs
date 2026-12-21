use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use inkwell::values::AnyValueEnum;

use crate::{
    rtyast_new::{
        builtin::{ArgumentValue, ArrayTy, ConstVal, PointerTy},
        channel::ChannelValue,
        event::EventValue,
        import::ImportValue,
        memory_mapping::MappingValue,
        memory_region::MemoryRegionValue,
        process::ProcessValue,
        protection_domain::ProtectionDomainValue,
    },
    typ::{rtyp::Typ, typ},
};

#[derive(Debug, Clone)]
pub enum Value {
    LLVMVal, /*(AnyValueEnum)*/
    Const(ConstVal),
    MemoryRegion(MemoryRegionValue),
    ProtectionDomain(ProtectionDomainValue),
    Channel(ChannelValue),
    Import(ImportValue),
    Mapping(MappingValue),
    Event(EventValue),
    Process(ProcessValue),
    Argument(ArgumentValue),
}

#[derive(Debug, Clone)]
pub struct Scope {
    pub values: HashMap<String, (Option<Value>, Rc<RefCell<Typ>>)>,
    pub typ: HashMap<typ::Typ, Rc<RefCell<Typ>>>,
    pub parent: Option<Rc<RefCell<Scope>>>,
}

impl Scope {
    pub fn get_type(&mut self, typ: typ::Typ) -> Option<Rc<RefCell<Typ>>> {
        match self.typ.get(&typ) {
            None => match &self.parent.clone() {
                None => self.create_default_type(typ),
                Some(p) => match p.borrow_mut().get_type(typ.clone()) {
                    Some(t) => Some(t),
                    None => self.create_default_type(typ),
                },
            },
            Some(t) => Some(t.clone()),
        }
    }

    fn create_default_type(&mut self, typ: typ::Typ) -> Option<Rc<RefCell<Typ>>> {
        match self.typ.get(&typ) {
            None => match typ.clone() {
                typ::Typ::Void => Some(self.insert_type(typ, Typ::Void)),
                typ::Typ::Bool => Some(self.insert_type(typ, Typ::Bool)),
                typ::Typ::SChar => Some(self.insert_type(typ, Typ::SChar)),
                typ::Typ::UChar => Some(self.insert_type(typ, Typ::UChar)),
                typ::Typ::Integer(it) => Some(self.insert_type(typ, Typ::Integer(it.into()))),
                typ::Typ::UInteger(ut) => Some(self.insert_type(typ, Typ::UInteger(ut.into()))),
                typ::Typ::Float(ft) => Some(self.insert_type(typ, Typ::Float(ft.into()))),
                typ::Typ::Array(at) => match self.get_type(*at.ty) {
                    Some(t) => {
                        Some(self.insert_type(typ, Typ::Array(ArrayTy { len: at.len, ty: t })))
                    }
                    None => None,
                },
                typ::Typ::Pointer(pt) => match self.get_type(*pt.ty) {
                    Some(t) => Some(self.insert_type(typ, Typ::Pointer(PointerTy { ty: t }))),
                    None => None,
                },
                _ => None,
            },
            Some(t) => Some(t.clone()),
        }
    }

    fn insert_type(&mut self, typ: typ::Typ, rtyp: Typ) -> Rc<RefCell<Typ>> {
        let t = Rc::new(RefCell::new(rtyp));
        self.typ.insert(typ, t.clone());
        t
    }

    pub fn get_var_type(&self, id: String) -> Option<Rc<RefCell<Typ>>> {
        match self.values.get(&id) {
            Some(v) => Some(v.1.clone()),
            None => match &self.parent {
                Some(p) => p.borrow().get_var_type(id),
                None => None,
            },
        }
    }
    pub fn get_var(&self, id: String) -> Option<Value> {
        match self.values.get(&id) {
            Some(v) => v.0.clone(),
            None => match &self.parent {
                Some(p) => p.borrow().get_var(id),
                None => None,
            },
        }
    }

    pub fn get_all_of_type(&self, typ: Rc<RefCell<Typ>>) -> Rc<[Value]> {
        let mut vs = vec![];
        for (name, (value, vtyp)) in &self.values {
            if *vtyp == typ {
                if let Some(v) = value {
                    vs.push(v.clone());
                }
            }
        }
        vs.into()
    }
}
