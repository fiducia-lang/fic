//! Statements of a function body (`OtherStatement`, parser.y:1045).

use std::fmt;

use super::decl::BlockLocalDecl;
use super::expr::Expr;
use super::{joined, INDENT};

/// A statement of a function body (`OtherStatement`, parser.y:1045).
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// The empty statement, `;`.
    Empty,
    /// An expression evaluated for effect, `e;`.
    Expr(Expr),
    /// `assert e;` — UTAP's assertion statement.
    Assert(Expr),
    /// `return e;`, or `return;` when the function is `void`.
    Return(Option<Expr>),
    /// `break;`.
    Break,
    /// `continue;`.
    Continue,
    /// `if (cond) { … } else { … }`.
    If {
        /// The condition.
        cond: Expr,
        /// The consequent.
        then: Vec<Stmt>,
        /// The alternative; empty for a bare `if`.
        els: Vec<Stmt>,
    },
    /// `while (cond) { … }`.
    While {
        /// The condition.
        cond: Expr,
        /// The body.
        body: Vec<Stmt>,
    },
    /// `for (init; cond; step) { … }`.
    For {
        /// Initialiser expressions.
        init: Vec<Expr>,
        /// Condition expressions.
        cond: Vec<Expr>,
        /// Step expressions.
        step: Vec<Expr>,
        /// The body.
        body: Vec<Stmt>,
    },
    /// A nested block, with its own block-local declarations.
    Block {
        /// Block-local declarations, which must precede every statement.
        decls: Vec<BlockLocalDecl>,
        /// The statements.
        body: Vec<Stmt>,
    },
    /// A block-local declaration in statement position.
    Decl(BlockLocalDecl),
    /// A comment line, printed as `// text`. Carries the traceability notes
    /// the lowering attaches to a foreign call.
    Comment(String),
}

impl Stmt {
    /// Print at the given nesting depth. [`fmt::Display`] is this at depth 0.
    fn fmt_at(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        let pad = INDENT.repeat(depth);
        match self {
            Stmt::Empty => write!(f, "{pad};"),
            Stmt::Expr(e) => write!(f, "{pad}{e};"),
            Stmt::Assert(e) => write!(f, "{pad}assert({e});"),
            Stmt::Return(Some(e)) => write!(f, "{pad}return {e};"),
            Stmt::Return(None) => write!(f, "{pad}return;"),
            Stmt::Break => write!(f, "{pad}break;"),
            Stmt::Continue => write!(f, "{pad}continue;"),
            Stmt::Comment(text) => {
                write!(f, "{pad}//{}{text}", if text.is_empty() { "" } else { " " })
            }
            Stmt::Decl(d) => write!(f, "{pad}{d}"),
            Stmt::If { cond, then, els } => {
                writeln!(f, "{pad}if ({cond}) {{")?;
                write_body(f, &[], then, depth + 1)?;
                if els.is_empty() {
                    write!(f, "{pad}}}")
                } else {
                    writeln!(f, "{pad}}} else {{")?;
                    write_body(f, &[], els, depth + 1)?;
                    write!(f, "{pad}}}")
                }
            }
            Stmt::While { cond, body } => {
                writeln!(f, "{pad}while ({cond}) {{")?;
                write_body(f, &[], body, depth + 1)?;
                write!(f, "{pad}}}")
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                write!(f, "{pad}for (")?;
                joined(f, init, ", ")?;
                f.write_str("; ")?;
                joined(f, cond, ", ")?;
                f.write_str("; ")?;
                joined(f, step, ", ")?;
                f.write_str(") {\n")?;
                write_body(f, &[], body, depth + 1)?;
                write!(f, "{pad}}}")
            }
            Stmt::Block { decls, body } => {
                writeln!(f, "{pad}{{")?;
                write_body(f, decls, body, depth + 1)?;
                write!(f, "{pad}}}")
            }
        }
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_at(f, 0)
    }
}

/// Print a brace body: declarations first (UTAP requires it), then statements,
/// each on its own line at `depth`.
pub(super) fn write_body(
    f: &mut fmt::Formatter<'_>,
    decls: &[BlockLocalDecl],
    body: &[Stmt],
    depth: usize,
) -> fmt::Result {
    let pad = INDENT.repeat(depth);
    for decl in decls {
        writeln!(f, "{pad}{decl}")?;
    }
    for stmt in body {
        stmt.fmt_at(f, depth)?;
        writeln!(f)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::uppaal::xta::*;

    #[test]
    fn nested_statements_indent() {
        let d = FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: "step".into(),
            params: Vec::new(),
            locals: Vec::new(),
            body: vec![Stmt::If {
                cond: Expr::ident("go"),
                then: vec![Stmt::Expr(Expr::assign(
                    Expr::ident("n"),
                    AssignOp::Assign,
                    Expr::Int(1),
                ))],
                els: vec![Stmt::Return(None)],
            }],
        };
        assert_eq!(
            d.to_string(),
            "void step() {\n    if (go) {\n        n = 1;\n    } else {\n        return;\n    }\n}"
        );
    }
}
