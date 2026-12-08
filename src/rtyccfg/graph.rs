use std::{cell::RefCell, rc::Rc};

use crate::{
    rtyast_new::{event::Event, expr::Expr},
    typ::scope::Scope,
};

#[derive(Debug, Clone)]
pub struct Ccfg {
    pub entry: u64,
    pub exits: Rc<[u64]>,
    pub edges: Rc<[Edge]>,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub source: u64,
    pub process_scope: Rc<RefCell<Scope>>,
    pub guard: Option<Expr>,
    pub label: Option<Label>,
    pub target: u64,
}

#[derive(Debug, Clone)]
pub enum Label {
    Event(Event),
    Declaration,
    Hang,
}
