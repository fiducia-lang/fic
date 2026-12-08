use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{
    rtyast_new::{
        expr::Expr,
        process::{Process, ProcessValue},
        system::System,
    },
    rtyccfg::graph::{Ccfg, Edge, Label},
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
        typ,
    },
};
/*
pub fn build(system: &System) {
    let system_scope = system.scope.borrow();
    let pds = system_scope.get_all_of_type(Rc::new(RefCell::new(Typ::ProtectionDomain)));
    for pd in pds.iter() {
        if let Value::ProtectionDomain(pd_val) = pd {
            let pd_scope = pd_val.scope.borrow();
            let init_process = pd_scope.get_var("init".to_string());
            if let Some(Value::Process(p)) = init_process {
                let init = to_ccfg(p);
            }
        }
    }
}

pub fn to_ccfg(process: ProcessValue) -> Ccfg {
    let edges = vec![];
    match process.body {
        Process::Skip => edges.push(Edge {
            source: 0,
            process_scope: process.scope.clone(),
            guard: None,
            label: None,
            target: 1,
        }),
    };

    Ccfg {
        entry: 0,
        exits: vec![].into(),
        edges: edges.into(),
    }
}

pub struct Flattener {
    edges: Vec<Edge>,
    refs: HashMap<String, u64>,
    next: u64,
    scope: Rc<RefCell<Scope>>,
}

impl Flattener {
    pub fn flatten(&mut self, process: Process, from: u64, to: u64, guard: Option<Expr>) {
        match process {
            Process::Decl(decl) => self.edges.push(Edge {
                source: from,
                process_scope: self.scope.clone(),
                guard,
                label: Some(Label::Declaration), // TODO!!
                target: to,
            }),
            Process::Choice { branches, default } => {
                for branch in branches {
                    self.flatten(branch, from, to, guard);
                }
                if let Some(default) = default {
                    self.flatten(*default, from, to, guard);
                }
            }
            Process::Guard(e, p) => self.flatten(*p, from, to, Some(e)),
            Process::Div => {}
        }
    }
}*/
