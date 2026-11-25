use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, RwLock},
};

use crate::{
    rtyast::{Program, Statement},
    typ::{rtyp::Typ, typ},
};

#[derive(Debug, Clone)]
pub struct MemoryRegionValue {
    pub phys_addr: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ProtectionDomainValue {
    pub priority: u8,
    pub irq: Option<u16>,
    pub budget: u32,
    pub period: u32,
    //pub program: Program,
}

#[derive(Debug, Clone)]
pub struct ChannelValue {
    pub sender: String,
    pub receiver: String,
    pub buffer: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SystemValue {
    pub pds: Rc<[String]>,
}

#[derive(Debug, Clone)]
pub struct ArgumentValue {
    pub arg_number: u64,
}

#[derive(Debug, Clone)]
pub struct ImportValue {
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct MappingValue {
    pub mem_region: String,
    pub vaddr: Option<u64>,
    pub cached: bool,
}

#[derive(Debug, Clone)]
pub struct EventValue {
    pub scope: Scope,
    pub body: Rc<[Statement]>,
}

#[derive(Debug, Clone)]
pub enum ConstVal {
    MemoryRegion(MemoryRegionValue),
    ProtectionDomain(ProtectionDomainValue),
    Channel(ChannelValue),
    System(SystemValue),
    Import(ImportValue),
    Mapping(MappingValue),
    Event(EventValue),
    Process,
    Lit,
}

#[derive(Debug, Clone)]
pub enum Value {
    LLVMVal,
    Const(ConstVal),
    Argument(ArgumentValue),
}

#[derive(Debug, Clone)]
pub struct Scope {
    pub values: HashMap<String, (Option<Value>, Rc<RefCell<Typ>>)>,
    pub typ: HashMap<typ::Typ, Rc<RefCell<Typ>>>,
    pub parent: Option<Rc<RefCell<Scope>>>,
}

impl Scope {
    pub fn get_type(&self, typ: typ::Typ) -> Option<Rc<RefCell<Typ>>> {
        match self.typ.get(&typ) {
            None => match &self.parent {
                None => None,
                Some(p) => p.borrow().get_type(typ),
            },
            Some(t) => Some(t.clone()),
        }
    }

    pub fn create_type(&self, typ: typ::Typ) -> Rc<RefCell<Typ>> {
        // TODO: IMPLEMENT
        self.typ.get(&typ).unwrap().clone()
    }
}
