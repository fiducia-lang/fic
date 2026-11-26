use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

use crate::{
    rtyast::{Assign, CExpr, Dbg, DbgArg, Process, Statement, VarDecl},
    tyast::{self, EvtDecl, RawAst},
    typ::{
        rtyp::{
            ArrayTy, ChannelTy, EventTy, MappingTy, MemoryRegionTy, PointerTy, ProcessTy,
            StructField, StructTy, Typ,
        },
        typ,
    },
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
    pub scope: Rc<RefCell<Scope>>,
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
    pub scope: Scope,
}

#[derive(Debug, Clone)]
pub struct MappingValue {
    pub mem_region: String,
    pub vaddr: Option<u64>,
    pub cached: bool,
}

#[derive(Debug, Clone)]
pub struct EventValue {
    pub scope: Rc<RefCell<Scope>>,
    pub body: Rc<[Statement]>,
}

#[derive(Debug, Clone)]
pub struct ProcessValue {
    pub scope: Rc<RefCell<Scope>>,
    pub body: Process,
}

#[derive(Debug, Clone)]
pub enum ConstVal {
    Lit,
}

#[derive(Debug, Clone)]
pub enum Value {
    LLVMVal,
    Const(ConstVal),
    MemoryRegion(MemoryRegionValue),
    ProtectionDomain(ProtectionDomainValue),
    Channel(ChannelValue),
    System(SystemValue),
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

pub struct System {
    pub system: Option<Rc<[String]>>,
    pub scope: Rc<RefCell<Scope>>,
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
}

pub fn build(ast: RawAst) -> System {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: None,
    }));
    let mut scope = scope_ref.borrow_mut();
    for st in &ast.system.structs {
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
        // TODO: CORRECT TYPE
        scope.values.insert(
            cd.name.clone(),
            (
                Some(Value::Const(ConstVal::Lit)),
                Rc::new(RefCell::new(Typ::Void)),
            ),
        );
    }

    for mr in &ast.system.memory_regions {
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
        let p_scope: Rc<RefCell<Scope>> =
            build_program(ast.programs.get(i).unwrap().clone(), scope_ref.clone());

        // TODO: FIX TYPE
        scope.values.insert(
            pd.name.clone(),
            (
                Some(Value::ProtectionDomain(ProtectionDomainValue {
                    priority: pd.priority,
                    irq: pd.irq,
                    budget: pd.budget,
                    period: pd.period,
                    scope: p_scope,
                })),
                Rc::new(RefCell::new(Typ::ProtectionDomain)),
            ),
        );
    }

    for channel in &ast.system.channels {
        // TODO: FIX TYPES
        let val = (
            Some(Value::Channel(ChannelValue {
                sender: channel.sender.clone(),
                receiver: channel.receiver.clone(),
                buffer: channel.buffer.clone().map(|a| a.region.clone()),
            })),
            Rc::new(RefCell::new(Typ::Channel(ChannelTy {
                kind: channel.kind.into(),
                payload_typ: channel.payload.clone().map(|a| scope.get_type(a).unwrap()),
            }))),
        );
        scope.values.insert(channel.name.clone(), val);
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

fn build_program(program: tyast::Program, parent: Rc<RefCell<Scope>>) -> Rc<RefCell<Scope>> {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
    }));

    for vd in &program.vars {
        let mut scope = scope_ref.borrow_mut();
        let var_type = scope.get_type(vd.type_name.clone()).unwrap();
        scope.values.insert(vd.var_name.clone(), (None, var_type));
    }

    // TODO: FIX TYPE
    for import in &program.imports {
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(
            import.alias.clone(),
            (
                Some(Value::Import(ImportValue {
                    path: import.path.clone(),
                    scope: Scope {
                        values: HashMap::new(),
                        typ: HashMap::new(),
                        parent: Some(scope_ref.clone()),
                    },
                })),
                Rc::new(RefCell::new(Typ::Import)),
            ),
        );
    }

    for mapping in &program.mappings {
        let mut scope = scope_ref.borrow_mut();
        scope.values.insert(
            mapping.name.clone(),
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
            ),
        );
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

    scope_ref.clone()
}

fn build_event(event: &EvtDecl, parent: Rc<RefCell<Scope>>) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
    }));
    let carriers;
    {
        let mut scope = scope_ref.borrow_mut();
        carriers = event
            .carriers
            .iter()
            .map(|a| scope.get_type(a.0.clone()).unwrap())
            .collect();
    }
    let ty = Rc::new(RefCell::new(Typ::Event(EventTy { carriers })));
    (
        Some(Value::Event(EventValue {
            scope: scope_ref.clone(),
            body: event
                .body
                .iter()
                .map(|s| build_statement(s, scope_ref.clone()))
                .collect(),
        })),
        ty.clone(),
    )
}

fn build_statement(statement: &tyast::Statement, scope: Rc<RefCell<Scope>>) -> Statement {
    match statement {
        tyast::Statement::Decl(d) => Statement::Decl(VarDecl {
            type_name: scope.borrow().get_type(d.type_name).unwrap(),
            var_name: d.var_name.clone(),
            span: d.span,
        }),
        tyast::Statement::Assign(a) => Statement::Assign(Assign {
            var_name: a.var_name,
            rhs: a.rhs, // TODO: FIX
            span: a.span,
        }),
        tyast::Statement::Call(c) => Statement::Call(CExpr {
            alias: c.alias,
            fn_name: c.fn_name,
            args: c.args,
            span: c.span,
        }),
        tyast::Statement::Dbg(d) => Statement::Dbg(Dbg {
            args: d
                .args
                .iter()
                .map(|a| match a {
                    tyast::DbgArg::Text(s) => DbgArg::Text(s.clone()),
                    tyast::DbgArg::Expr(e) => DbgArg::Expr(e),
                })
                .collect(),
            span: d.span,
        }),
    }
}

fn build_process(
    process: &tyast::ProcessDecl,
    parent: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
    }));

    let params;
    {
        let mut scope = scope_ref.borrow_mut();
        params = process
            .params
            .iter()
            .map(|a| scope.get_type(a.0.clone()).unwrap())
            .collect();
    }

    let ty = Rc::new(RefCell::new(Typ::Process(ProcessTy {
        bindings: Rc::new([]),
        params,
    })));
    (
        Some(Value::Process(ProcessValue {
            scope: scope_ref.clone(),
            body: process.body, // TODO: FIX
        })),
        ty.clone(),
    )
}
