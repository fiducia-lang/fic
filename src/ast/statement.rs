//! Statement AST nodes for the Fiducia language.
//!
//! Currently supports variable declarations (`ident: Type ;`). Assignment
//! and call statements are scaffolded but not yet implemented.

use serde::Serialize;
use std::ops::Range;

use super::expr::{CExpr, Expr};
use super::types::Type;

/// A statement in the Fiducia language.
#[derive(Debug, Clone, Serialize)]
pub enum Statement {
    /// Global variable declaration.
    /// Syntax: `varname: Type (= expr);`
    Decl(VarDecl),
    /// Assignment to an existing variable. Parser TBD.
    Assign(Assign),
    /// Function call as a statement. Parser TBD.
    Call(CExpr),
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
/// *global* — its scope is the entire file. The optional initialiser is
/// reserved syntax; parsing of `= expr` is deferred until the expression
/// grammar lands.
///
/// ```text
/// counter: int;              // global declaration without initialiser
/// ready: bool;               // boolean global
/// frame_size: uint32 = 64;   // (initialiser TBD)
/// ```
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VarDecl {
    /// The variable's type.
    pub type_name: Type,
    /// The variable's name.
    pub var_name: String,
    /// The optional initialiser.
    //initial: Option<Expr>,
    /// Error positioning.
    pub span: Range<usize>,
}

/// Assignment AST node.
#[derive(Debug, Clone, Serialize)]
pub struct Assign {
    /// The target variable's name.
    pub var_name: String,
    /// The right-hand side expression.
    pub rhs: Expr,
    /// Byte span of the whole statement, `x = e;`, so a diagnostic about
    /// the target (not just `rhs`) has somewhere to point.
    pub span: Range<usize>,
}
