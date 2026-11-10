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
    /// A variable declaration.
    /// Syntax: `varname: Type (= expr);`
    Decl(VarDecl),
    /// Assignment to an existing variable. Parser TBD.
    Assign(Assign),
    /// Function call as a statement. Parser TBD.
    Call(CExpr),
    /// Debug output: `dbg(arg, ...);`.
    Dbg(Dbg),
}

/// Debug output, `dbg("round ", r);`: a line of its arguments.
///
/// The language reference: [Debug Output](https://fiducia-lang.github.io/docs/lang-spec/items/debug-output.html).
#[derive(Debug, Clone, Serialize)]
pub struct Dbg {
    /// The arguments, printed in order.
    pub args: Vec<DbgArg>,
    /// Byte span of the whole statement, `dbg(..);`.
    pub span: Range<usize>,
}

/// A [`Dbg`] argument.
#[derive(Debug, Clone, Serialize)]
pub enum DbgArg {
    /// A text literal, its escapes resolved.
    Text(String),
    /// An integer expression.
    Expr(Expr),
}

/// A variable declaration, `name: Type;`; at the top of a `.fi`, a global.
///
/// The language reference:
/// [Variable Declarations](https://fiducia-lang.github.io/docs/lang-spec/items/variable-declarations.html).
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
    /// Byte span of the whole statement, `x = e;`.
    pub span: Range<usize>,
}
