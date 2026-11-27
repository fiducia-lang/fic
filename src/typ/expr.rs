use std::{cell::RefCell, rc::Rc};

use crate::{
    rtyast_new::expr::{Expr, ExprKind, Lit, UnaryOp},
    typ::{
        check::Checker,
        rtyp::{InferTy, Typ},
        scope::{Scope, Value},
    },
};

impl Checker for Lit {
    fn check_type(&mut self, scope: &Scope) -> Rc<RefCell<Typ>> {
        match self {
            Lit::Bool(_) => Rc::new(RefCell::new(Typ::Bool)),
            _ => Rc::new(RefCell::new(Typ::Unknown(InferTy::Integer))), // TODO: ADD MINIMUM SIZE FOR THE INFER TYPE
        }
    }
}

impl Checker for Expr {
    fn check_type(&mut self, scope: &Scope) -> Rc<RefCell<Typ>> {
        let typ = self.ty.borrow().clone();
        match typ {
            Typ::Unknown(_) => {
                self.ty = match &mut self.kind {
                    ExprKind::Lit(l) => l.check_type(scope),
                    ExprKind::Var(v) => match scope.get_var_type(v.clone()) {
                        None => Rc::new(RefCell::new(Typ::Error)),
                        Some(t) => t,
                    },
                    ExprKind::Call(c) => {
                        if let Some(import) = scope.get_var(c.alias.clone()) {
                            let fn_type = match import {
                                Value::Import(i) => {
                                    if let Some(f) =
                                        i.scope.borrow().get_var_type(c.fn_name.clone())
                                    {
                                        match &*f.borrow() {
                                            Typ::Function(f) => f.clone(),
                                            _ => return Rc::new(RefCell::new(Typ::Error)),
                                        }
                                    } else {
                                        return Rc::new(RefCell::new(Typ::Error));
                                    }
                                }
                                _ => return Rc::new(RefCell::new(Typ::Error)),
                            };

                            for (i, arg) in c.args.iter_mut().enumerate() {
                                match fn_type.args.get(i) {
                                    None => return Rc::new(RefCell::new(Typ::Error)),
                                    Some(a) => {
                                        if arg.check_type(scope) != a.clone() {
                                            return Rc::new(RefCell::new(Typ::Error));
                                        }
                                    }
                                }
                            }
                            fn_type.ret.clone()
                        } else {
                            return Rc::new(RefCell::new(Typ::Error));
                        }
                    }
                    // TODO: ONLY ALLOW SIZED TYPES
                    ExprKind::Sizeof(_) => Rc::new(RefCell::new(Typ::Unknown(InferTy::Integer))),
                    ExprKind::Unary { op, operand } => {
                        let expr_type = operand.check_type(scope);
                        match op {
                            UnaryOp::Neg => {
                                todo!()
                            }
                            _ => todo!(),
                        }
                    }
                    ExprKind::Binary { op, lhs, rhs } => {
                        let lhs_typ = lhs.check_type(scope);
                        let rhs_typ = rhs.check_type(scope);
                        match op {
                            _ => Rc::new(RefCell::new(Typ::Error)),
                        }
                    }
                    ExprKind::Field { expr, field } => {
                        let expr_typ = expr.check_type(scope);
                        let field_typ = match &*expr_typ.borrow() {
                            Typ::Struct(s) => {
                                for f in s.fields.iter() {
                                    if f.name == field.clone() {
                                        return f.ty.clone();
                                    }
                                }
                                return Rc::new(RefCell::new(Typ::Error));
                            }
                            _ => Rc::new(RefCell::new(Typ::Error)),
                        };
                        field_typ
                    }
                    ExprKind::Cast { expr, ty } => {
                        let _expr_type = expr.check_type(scope);
                        // TODO: CHECK IF expr_type CAN CAST BEFORE RETURNING
                        ty.clone()
                    }
                }
            }
            _ => {}
        };
        self.ty.clone()
    }
}
