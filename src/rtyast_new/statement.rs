use std::{cell::RefCell, rc::Rc};

use crate::{
    rtyast_new::expr::{build_expr, CExpr, Expr},
    tyast,
    typ::{rtyp::Typ, scope::Scope},
};

#[derive(Debug, Clone)]
pub enum Statement {
    Decl(VarDecl),
    Assign(Assign),
    Call(CExpr),
    Dbg(Dbg),
}

#[derive(Debug, Clone)]
pub struct Dbg {
    pub args: Vec<DbgArg>,
}

#[derive(Debug, Clone)]
pub enum DbgArg {
    Text(String),
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub type_name: Rc<RefCell<Typ>>,
    pub var_name: String,
}

#[derive(Debug, Clone)]
pub struct Assign {
    pub var_name: String,
    pub rhs: Expr,
}

pub fn build_statement(statement: &tyast::Statement, scope: Rc<RefCell<Scope>>) -> Statement {
    match statement {
        tyast::Statement::Decl(d) => Statement::Decl(VarDecl {
            type_name: scope.borrow_mut().get_type(d.type_name.clone()).unwrap(),
            var_name: d.var_name.clone(),
        }),
        tyast::Statement::Assign(a) => Statement::Assign(Assign {
            var_name: a.var_name.clone(),
            rhs: build_expr(&a.rhs, scope.clone()),
        }),
        tyast::Statement::Call(c) => Statement::Call(CExpr {
            alias: c.alias.clone(),
            fn_name: c.fn_name.clone(),
            args: c
                .args
                .iter()
                .map(|e| build_expr(e, scope.clone()))
                .collect(),
        }),
        tyast::Statement::Dbg(d) => Statement::Dbg(Dbg {
            args: d
                .args
                .iter()
                .map(|a| match a {
                    tyast::DbgArg::Text(s) => DbgArg::Text(s.clone()),
                    tyast::DbgArg::Expr(e) => DbgArg::Expr(build_expr(e, scope.clone())),
                })
                .collect(),
        }),
    }
}
