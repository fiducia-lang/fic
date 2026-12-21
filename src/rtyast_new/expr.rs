//! Expression definitions

use std::{cell::RefCell, ops::Range, rc::Rc};

use serde::Serialize;

use crate::{
    tyast,
    typ::{
        check::Checker,
        rtyp::{InferTy, Typ},
        scope::{Scope, Value},
        typ,
    },
};

/// A literal value — the base case of the expression grammar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Lit {
    /// Decimal integer literal, e.g. `42`.
    Int(i64),
    /// Hex integer literal, e.g. `0xFF` or `0x3_000_000`.
    Hex(u64),
    /// Boolean literal: `true` or `false`.
    Bool(bool),
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum UnaryOp {
    /// Arithmetic negation: `-e`
    Neg,
    /// Logical not: `!e`
    Not,
    /// Bitwise complement: `~e`
    BitNot,
}

impl UnaryOp {
    /// The operator's spelling.
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::BitNot => "~",
        }
    }
}

/// Binary operators, grouped by category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BinaryOp {
    // Arithmetic
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,

    // Comparison
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,

    // Logical
    /// `&&`
    And,
    /// `||`
    Or,

    // Bitwise
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
}

impl BinaryOp {
    #[must_use]
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        )
    }

    #[must_use]
    pub fn is_logical(self) -> bool {
        matches!(self, BinaryOp::And | BinaryOp::Or)
    }

    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitOr => "|",
            BinaryOp::BitXor => "^",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
        }
    }

    pub fn prec(self) -> u8 {
        match self {
            BinaryOp::Or => 1,
            BinaryOp::And => 2,
            BinaryOp::BitOr => 3,
            BinaryOp::BitXor => 4,
            BinaryOp::BitAnd => 5,
            BinaryOp::Eq | BinaryOp::Ne => 6,
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => 7,
            BinaryOp::Shl | BinaryOp::Shr => 8,
            BinaryOp::Add | BinaryOp::Sub => 9,
            BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => 10,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Lit(Lit),
    Var(String),
    Call(CExpr),
    Sizeof(Rc<RefCell<Typ>>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Field {
        expr: Box<Expr>,
        field: String,
    },
    Cast {
        expr: Box<Expr>,
        ty: Rc<RefCell<Typ>>,
    },
}

#[derive(Debug, Clone)]
pub struct CExpr {
    pub alias: String,
    pub fn_name: String,
    pub args: Vec<Expr>,
}

pub fn build_expr(expr: &tyast::Expr, scope: Rc<RefCell<Scope>>) -> Expr {
    let expr_kind = match &expr.kind {
        tyast::ExprKind::Lit(l) => ExprKind::Lit(match l {
            tyast::Lit::Hex(u) => Lit::Hex(*u),
            tyast::Lit::Bool(b) => Lit::Bool(*b),
            tyast::Lit::Int(i) => Lit::Int(*i),
        }),
        tyast::ExprKind::Var(v) => ExprKind::Var(v.clone()),
        tyast::ExprKind::Call(c) => ExprKind::Call(CExpr {
            alias: c.alias.clone(),
            fn_name: c.fn_name.clone(),
            args: c
                .args
                .iter()
                .map(|e| build_expr(e, scope.clone()))
                .collect(),
        }),
        tyast::ExprKind::Sizeof(t) => {
            ExprKind::Sizeof(scope.borrow_mut().get_type(t.clone()).unwrap())
        }
        tyast::ExprKind::Unary { op, operand } => ExprKind::Unary {
            op: match op {
                tyast::UnaryOp::Not => UnaryOp::Not,
                tyast::UnaryOp::BitNot => UnaryOp::BitNot,
                tyast::UnaryOp::Neg => UnaryOp::Neg,
            },
            operand: Box::new(build_expr(operand.as_ref(), scope.clone())),
        },
        tyast::ExprKind::Field { expr, field } => ExprKind::Field {
            expr: Box::new(build_expr(expr.as_ref(), scope.clone())),
            field: field.clone(),
        },
        tyast::ExprKind::Cast { expr, ty } => ExprKind::Cast {
            expr: Box::new(build_expr(expr.as_ref(), scope.clone())),
            ty: scope.borrow_mut().get_type(ty.clone()).unwrap(),
        },
        tyast::ExprKind::Binary { op, lhs, rhs } => todo!(),
    };
    Expr {
        kind: expr_kind,
        ty: scope.borrow_mut().get_type(expr.ty.clone()).unwrap(),
    }
}

impl Checker for Lit {
    fn check_type(&mut self, scope: Rc<RefCell<Scope>>) -> bool {
        true
    }

    fn infer_type(&mut self, scope: Rc<RefCell<Scope>>) -> Rc<RefCell<Typ>> {
        match self {
            Lit::Bool(_) => scope.borrow_mut().get_type(typ::Typ::Bool).unwrap(),
            Lit::Int(v) => Rc::new(RefCell::new(Typ::Unknown(InferTy::Integer {
                signed: false,
                min_size: 64 - i64::leading_zeros(*v) as usize,
            }))),
            Lit::Hex(v) => Rc::new(RefCell::new(Typ::Unknown(InferTy::Integer {
                signed: false,
                min_size: 64 - u64::leading_zeros(*v) as usize,
            }))),
        }
    }
}

impl Checker for Expr {
    fn check_type(&mut self, scope: Rc<RefCell<Scope>>) -> bool {
        todo!();
    }

    /// Basic type inferer for expressions (INCOMPLETE!!!)
    fn infer_type(&mut self, scope: Rc<RefCell<Scope>>) -> Rc<RefCell<Typ>> {
        let typ = self.ty.borrow().clone();
        match typ {
            Typ::Unknown(_) => {
                self.ty = match &mut self.kind {
                    ExprKind::Lit(l) => l.infer_type(scope),
                    ExprKind::Var(v) => match scope.borrow().get_var_type(v.clone()) {
                        None => Rc::new(RefCell::new(Typ::Error)),
                        Some(t) => t,
                    },
                    ExprKind::Call(c) => {
                        let v = scope.borrow().get_var(c.alias.clone());
                        if let Some(import) = v {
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
                                        if arg.infer_type(scope.clone()) != a.clone() {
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
                    ExprKind::Sizeof(_) => Rc::new(RefCell::new(Typ::Unknown(InferTy::Integer {
                        signed: false,
                        min_size: todo!(),
                    }))),
                    ExprKind::Unary { op, operand } => {
                        let expr_type = operand.infer_type(scope.clone());
                        match op {
                            UnaryOp::Neg => {
                                todo!()
                            }
                            _ => todo!(),
                        }
                    }
                    ExprKind::Binary { op, lhs, rhs } => {
                        let lhs_typ = lhs.infer_type(scope.clone());
                        let rhs_typ = rhs.infer_type(scope.clone());
                        match op {
                            _ => Rc::new(RefCell::new(Typ::Error)),
                        }
                    }
                    ExprKind::Field { expr, field } => {
                        let expr_typ = expr.infer_type(scope);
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
                        let _expr_type = expr.infer_type(scope);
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
