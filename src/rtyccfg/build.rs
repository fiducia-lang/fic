use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::{
    rtyast_new::{
        expr::{BinaryOp, Expr, ExprKind},
        process::{Process, ProcessValue},
        system::System,
    },
    rtyccfg::{
        graph::{Ccfg, Edge, Label},
        system::Orchestration,
    },
    typ::{
        rtyp::Typ,
        scope::{Scope, Value},
        typ,
    },
};

/// Builds a System of CCFGs from an rtyast_new System
///
/// Currently doesn't query for entry bindings and uses hardcoded Init and Notified names for
/// processes. This is to be fixed.
pub fn build(system: &System) -> super::system::System {
    let system_scope = system.scope.borrow();
    let mut orchestrations = vec![];
    let pds = system_scope.get_all_of_type(Rc::new(RefCell::new(Typ::ProtectionDomain)));
    for pd in pds.iter() {
        if let Value::ProtectionDomain(pd_val) = pd {
            let pd_scope = pd_val.scope.borrow();
            let init_process = pd_scope.get_var("Init".to_string());
            if let Some(Value::Process(p)) = init_process {
                let init = to_ccfg("Init".to_string(), p);
                let notified_process = pd_scope.get_var("Notified".to_string());
                if let Some(Value::Process(p)) = notified_process {
                    let notified = to_ccfg("Notified".to_string(), p);
                    orchestrations.push(Orchestration {
                        init: init,
                        notified: notified,
                        protected: None,
                    });
                }
            }
        }
    }
    super::system::System {
        programs: orchestrations,
    }
}

pub fn to_ccfg(name: String, process: ProcessValue) -> Ccfg {
    let mut flattener = Flattener {
        edges: vec![],
        refs: HashMap::new(),
        next: 2,
    };
    flattener.refs.insert(name, 0);

    flattener.flatten(process.body, 0, 1, None, process.scope.clone());

    Ccfg {
        entry: 0,
        exits: vec![1].into(),
        edges: flattener.edges.iter().map(|e| e.clone()).collect(),
    }
}

pub struct Flattener {
    edges: Vec<Edge>,
    refs: HashMap<String, u64>,
    next: u64,
}

impl Flattener {
    /// Flattens a process into a graph of edges of a CCFG and inlines any process references.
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
                process_scope: scope.clone(),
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
                    process_scope: scope.clone(),
                    guard,
                    label: Some(Label::Hang),
                    target: self.next,
                });
                self.edges.push(Edge {
                    source: self.next,
                    process_scope: scope.clone(),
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
                    process_scope: scope.clone(),
                    guard: None,
                    label: None,
                    target: to,
                })
            }
            Process::Skip => self.edges.push(Edge {
                source: from,
                process_scope: scope.clone(),
                guard,
                label: None,
                target: to,
            }),
            Process::Prefix(e, p) => {
                let label = Some(Label::Event(e));
                match *p {
                    Process::Decl(_) | Process::Skip => self.edges.push(Edge {
                        source: from,
                        process_scope: scope.clone(),
                        guard,
                        label,
                        target: to,
                    }),
                    Process::ProcessRef { name, params } => match self.refs.get(&name) {
                        Some(i) => {
                            self.edges.push(Edge {
                                source: from,
                                process_scope: scope.clone(),
                                guard,
                                label,
                                target: i.clone(),
                            });
                        }
                        None => {
                            let s = scope.borrow_mut();
                            let process_value = s.get_var(name.clone());
                            if let Some(Value::Process(p)) = process_value {
                                self.edges.push(Edge {
                                    source: from,
                                    process_scope: scope.clone(),
                                    guard,
                                    label,
                                    target: self.next,
                                });
                                self.refs.insert(name, self.next);
                                self.next += 1;
                                self.flatten(p.body, self.next - 1, to, None, p.scope.clone());
                            } else {
                                panic!("No process called {}", name);
                            }
                        }
                    },
                    rest => {
                        self.edges.push(Edge {
                            source: from,
                            process_scope: scope.clone(),
                            guard,
                            label,
                            target: self.next,
                        });
                        self.next += 1;
                        self.flatten(rest, self.next - 1, to, None, scope.clone())
                    }
                }
            }
            Process::ProcessRef { name, params } => match self.refs.get(&name) {
                Some(i) => {
                    self.edges.push(Edge {
                        source: from,
                        process_scope: scope.clone(),
                        guard,
                        label: None,
                        target: i.clone(),
                    });
                }
                None => {
                    let s = scope.borrow_mut();
                    let process_value = s.get_var(name.clone());
                    if let Some(Value::Process(p)) = process_value {
                        self.edges.push(Edge {
                            source: from,
                            process_scope: scope.clone(),
                            guard,
                            label: None,
                            target: self.next,
                        });
                        self.refs.insert(name, self.next);
                        self.next += 1;
                        self.flatten(p.body, self.next - 1, to, None, p.scope.clone());
                    } else {
                        panic!("No process called {}", name);
                    }
                }
            },
        }
    }
}
