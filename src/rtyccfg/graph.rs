use std::{cell::RefCell, rc::Rc};

use crate::{
    rtyast_new::{event::Event, expr::Expr},
    typ::scope::Scope,
};

/// Process CCFG, defines the list of edges along the graph as well as its entry and exits.
#[derive(Debug, Clone)]
pub struct Ccfg {
    pub entry: u64,
    pub exits: Rc<[u64]>,
    pub edges: Rc<[Edge]>,
}

/// Edge of the CCFG with the nodes it goes from and to, and keeps track of guards and events that
/// occur along the edge. Keeps track of the scope of the process the edge was flattened from.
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
    Hang,
}
