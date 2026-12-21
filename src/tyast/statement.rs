//! Statement AST nodes for the Fiducia language.
//!
//! Currently supports variable declarations (`ident: Type ;`). Assignment
//! and call statements are scaffolded but not yet implemented.

use serde::Serialize;
use std::ops::Range;

use crate::{ast, typ::typ::Typ};

use super::expr::{CExpr, Expr};

/// A statement in the Fiducia language.
#[derive(Debug, Clone)]
pub enum Statement {
    /// A variable declaration: `varname: Type;`.
    Decl(VarDecl),
    /// Assignment to an existing variable: `x = e;`.
    Assign(Assign),
    /// Function call as a statement: `alias.f(..);`.
    Call(CExpr),
}

impl From<ast::Statement> for Statement {
    fn from(value: ast::Statement) -> Self {
        match value {
            ast::Statement::Decl(d) => Statement::Decl(d.into()),
            ast::Statement::Assign(a) => Statement::Assign(a.into()),
            ast::Statement::Call(c) => Statement::Call(c.into()),
            _ => panic!("No debug statements!!!"),
        }
    }
}

/// A variable declaration.
///
/// ## Syntax
///
/// ```text
/// varname: Type [= expr] ;
/// ```
///
/// When declared at the top level of a `.fi` file, the variable is a
/// *global* — its scope is the entire file. There is no initialiser
/// yet: `= expr` does not parse.
///
/// ```text
/// counter: int;              // global
/// ready: bool;               // boolean global
/// ```
///
/// Language reference: [Variable Declarations](https://fiducia-lang.github.io/docs/lang-spec/items/variable-declarations.html).
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    /// The variable's type.
    pub type_name: Typ,
    /// The variable's name.
    pub var_name: String,
    /// The optional initialiser.
    //initial: Option<Expr>,
    /// Error positioning.
    pub span: Range<usize>,
}

impl From<ast::VarDecl> for VarDecl {
    fn from(value: ast::VarDecl) -> Self {
        VarDecl {
            type_name: value.type_name.into(),
            var_name: value.var_name,
            span: value.span,
        }
    }
}

/// Assignment AST node.
#[derive(Debug, Clone)]
pub struct Assign {
    /// The target variable's name.
    pub var_name: String,
    /// The right-hand side expression.
    pub rhs: Expr,
    /// Byte span of the whole statement, `x = e;`.
    pub span: Range<usize>,
}

impl From<ast::Assign> for Assign {
    fn from(value: ast::Assign) -> Self {
        Self {
            var_name: value.var_name,
            rhs: value.rhs.into(),
            span: value.span,
        }
    }
}
