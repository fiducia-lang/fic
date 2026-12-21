//! Type and value definitions for named processes and their bodies.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{
    rtyast_new::{
        event::{build_event_body, Event},
        expr::{build_expr, Expr},
        statement::VarDecl,
    },
    tyast::{self, ProcessDecl},
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum MicrokitBindings {
    Init,
    Notified,
    Protected,
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum EntryBinding {
    Microkit(MicrokitBindings),
}

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct ProcessTy {
    pub bindings: Rc<[EntryBinding]>,
    pub params: Rc<[Rc<RefCell<Typ>>]>,
}

#[derive(Debug, Clone)]
pub struct ProcessValue {
    pub scope: Rc<RefCell<Scope>>,
    pub body: Process,
}

#[derive(Debug, Clone)]
pub enum Process {
    Skip,
    Div,
    Prefix(Event, Box<Process>),
    Seq(Vec<Process>),
    Choice {
        branches: Vec<Process>,
        default: Option<Box<Process>>,
    },
    Guard(Expr, Box<Process>),
    ProcessRef {
        name: String,
        params: Vec<Expr>,
    },
    Decl(VarDecl),
}

pub fn build_process_body(process: &tyast::Process, scope: Rc<RefCell<Scope>>) -> Process {
    match process {
        tyast::Process::Skip => Process::Skip,
        tyast::Process::Div => Process::Div,
        tyast::Process::Prefix(e, p) => Process::Prefix(
            build_event_body(e, scope.clone()),
            Box::new(build_process_body(p.as_ref(), scope.clone())),
        ),
        tyast::Process::Seq(v) => Process::Seq(
            v.iter()
                .map(|p| build_process_body(p, scope.clone()))
                .collect(),
        ),
        tyast::Process::Choice { branches, default } => Process::Choice {
            branches: branches
                .iter()
                .map(|p| build_process_body(p, scope.clone()))
                .collect(),
            default: default
                .clone()
                .map(|d| Box::new(build_process_body(d.as_ref(), scope.clone()))),
        },
        tyast::Process::Guard(e, p) => Process::Guard(
            build_expr(e, scope.clone()),
            Box::new(build_process_body(p.as_ref(), scope.clone())),
        ),
        tyast::Process::ProcessRef {
            name,
            params,
            span: _,
        } => Process::ProcessRef {
            name: name.clone(),
            params: params
                .iter()
                .map(|p| build_expr(p, scope.clone()))
                .collect(),
        },
        tyast::Process::Decl(v) => Process::Decl(VarDecl {
            type_name: scope.borrow_mut().get_type(v.type_name.clone()).unwrap(),
            var_name: v.var_name.clone(),
        }),
    }
}

pub fn build_process(
    process: &ProcessDecl,
    parent: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
        clang_reader: None,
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
            body: build_process_body(&process.body, scope_ref.clone()), // TODO: FIX
        })),
        ty.clone(),
    )
}
