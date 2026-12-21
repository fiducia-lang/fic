//! Type and value definitions for events.
use std::{cell::RefCell, collections::HashMap, range::Range, rc::Rc};

use crate::{
    rtyast_new::{
        expr::{build_expr, Expr},
        statement::{build_statement, Statement},
    },
    tyast::{self, EvtDecl},
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
    },
};

#[derive(Clone, Eq, PartialEq, Debug)]
pub struct EventTy {
    pub carriers: Rc<[Rc<RefCell<Typ>>]>,
}

#[derive(Debug, Clone)]
pub struct EventValue {
    pub scope: Rc<RefCell<Scope>>,
    pub body: Rc<[Statement]>,
}

#[derive(Debug, Clone)]
pub enum Event {
    CPEvent { name: String, carriers: Vec<Expr> },
    CMEvent { channel: String, kind: CommKind },
    IEVENT { irq: u32, kind: IrqKind },
}

#[derive(Debug, Clone)]
pub enum CommKind {
    Recv { var: Option<String> },
    Send { expr: Option<Expr> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrqKind {
    Await,
    Ack,
}

pub fn build_event_body(event: &tyast::Event, scope: Rc<RefCell<Scope>>) -> Event {
    match event {
        tyast::Event::CMEvent {
            channel,
            kind,
            span: _,
        } => Event::CMEvent {
            channel: channel.clone(),
            kind: match kind {
                tyast::CommKind::Send { expr } => CommKind::Send {
                    expr: expr.clone().map(|e| build_expr(&e, scope.clone())),
                },
                tyast::CommKind::Recv { var } => CommKind::Recv { var: var.clone() },
            },
        },
        tyast::Event::IEVENT { irq, kind } => Event::IEVENT {
            irq: *irq,
            kind: match kind {
                tyast::IrqKind::Ack => IrqKind::Ack,
                tyast::IrqKind::Await => IrqKind::Await,
            },
        },
        tyast::Event::CPEvent {
            name,
            carriers,
            span: _,
        } => Event::CPEvent {
            name: name.clone(),
            carriers: carriers
                .iter()
                .map(|e| build_expr(e, scope.clone()))
                .collect(),
        },
    }
}

pub fn build_event(
    event: &EvtDecl,
    parent: Rc<RefCell<Scope>>,
) -> (Option<Value>, Rc<RefCell<Typ>>) {
    let scope_ref = Rc::new(RefCell::new(Scope {
        values: HashMap::new(),
        typ: HashMap::new(),
        parent: Some(parent),
        clang_reader: None,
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
