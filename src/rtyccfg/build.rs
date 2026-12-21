use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{
    rtyast_new::{
        expr::{BinaryOp, Expr, ExprKind},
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
    /*match process.body {
        Process::Skip => edges.push(Edge {
            source: 0,
            process_scope: process.scope.clone(),
            guard: None,
            label: None,
            target: 1,
        }),
    };*/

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
    pub fn flatten(
        &mut self,
        process: Process,
        from: u64,
        to: u64,
        guard: Option<Expr>,
        scope: Rc<RefCell<Scope>>,
    ) {
        match process {
            Process::Decl(_) => self.edges.push(Edge {
                source: from,
                process_scope: self.scope.clone(),
                guard,
                label: None,
                target: to,
            }),
            Process::Choice { branches, default } => {
                for branch in branches {
                    self.flatten(branch, from, to, guard.clone(), scope.clone());
                }
                if let Some(default) = default {
                    self.flatten(*default, from, to, guard, scope);
                }
            }
            Process::Guard(e, p) => {
                let mut guard_expr;
                if let Some(g) = guard {
                    guard_expr = Expr {
                        kind: ExprKind::Binary {
                            op: BinaryOp::And,
                            lhs: Box::new(g),
                            rhs: Box::new(e),
                        },
                        ty: scope.borrow_mut().get_type(typ::Typ::Bool).unwrap(),
                    };
                } else {
                    guard_expr = e;
                }
                self.flatten(*p, from, to, Some(guard_expr), scope)
            }
            Process::Div => {
                self.edges.push(Edge {
                    source: from,
                    process_scope: self.scope.clone(),
                    guard,
                    label: Some(Label::Hang),
                    target: self.next,
                });
                self.edges.push(Edge {
                    source: self.next,
                    process_scope: self.scope.clone(),
                    guard: None,
                    label: Some(Label::Hang),
                    target: self.next,
                });
                self.next += 1;
            }
            Process::Seq(ps) => {
                let mut prev = from;
                for p in ps {
                    if prev == from {
                        self.flatten(p, prev, self.next, guard.clone(), scope.clone());
                    } else {
                        self.flatten(p, prev, self.next, None, scope.clone());
                    }
                    prev = self.next;
                    self.next += 1;
                }
                self.edges.push(Edge {
                    source: prev,
                    process_scope: self.scope.clone(),
                    guard: None,
                    label: None,
                    target: to,
                })
            }
            Process::Skip => self.edges.push(Edge {
                source: from,
                process_scope: self.scope.clone(),
                guard,
                label: None,
                target: to,
            }),
            Process::Prefix(e, p) => {
                let label = Some(Label::Event(e));
                match *p {
                    Process::Decl(_) | Process::Skip => self.edges.push(Edge {
                        source: from,
                        process_scope: self.scope.clone(),
                        guard,
                        label,
                        target: to,
                    }),
                    Process::ProcessRef { name, params } => {
                        todo!()
                    }
                    rest => {
                        self.edges.push(Edge {
                            source: from,
                            process_scope: self.scope.clone(),
                            guard,
                            label,
                            target: self.next,
                        });
                        self.next += 1;
                        self.flatten(rest, self.next - 1, to, None, scope)
                    }
                }
            }
            Process::ProcessRef { name, params } => {
                todo!()
            }
        }
    }
}
