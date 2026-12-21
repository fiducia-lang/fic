//! Expression AST nodes for the Fiducia expression language.
//!
//! # Grammar
//!
//! ```text
//! e   ::= v                       -- literal
//!       | x                       -- variable reference
//!       | alias.fn(args)          -- function call
//!       | sizeof(T)               -- size of type T
//!       | uop e                   -- unary
//!       | e binop e               -- binary
//!
//!       | e.field                 -- field access (base restricted to
//!                                    a variable, call, or field chain)
//!
//! v   ::= int_lit                 -- decimal integer, e.g. 42
//!       | hex_lit                 -- hex integer, e.g. 0xFF
//!       | bool_lit                -- true | false
//!
//! uop   ::= - | ! | ~
//! binop ::= + | - | * | / | %
//!         | == | != | < | <= | > | >=
//!         | && | ||
//!         | & | | | ^ | << | >>
//! ```
//!
//! # Operator precedence (loosest → tightest)
//!
//! | Level | Operators              |
//! |-------|------------------------|
//! | 1     | `\|\|`                 |
//! | 2     | `&&`                   |
//! | 3     | `\|`                   |
//! | 4     | `^`                    |
//! | 5     | `&`                    |
//! | 6     | `==`, `!=`             |
//! | 7     | `<`, `<=`, `>`, `>=`   |
//! | 8     | `<<`, `>>`             |
//! | 9     | `+`, `-`               |
//! | 10    | `*`, `/`, `%`          |
//! | 11    | unary `-`, `!`, `~`    |
//! | 12    | primary atoms          |
//!
//! Language reference: [Expressions](https://fiducia-lang.github.io/docs/lang-spec/expressions.html).

use std::ops::Range;

use serde::Serialize;

use crate::{
    ast,
    typ::typ::{InferTy, Typ},
};

// ============================================================================
// Literal values
// ============================================================================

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

impl From<ast::Lit> for Lit {
    fn from(value: ast::Lit) -> Self {
        match value {
            ast::Lit::Int(i) => Lit::Int(i),
            ast::Lit::Hex(u) => Lit::Hex(u),
            ast::Lit::Bool(b) => Lit::Bool(b),
        }
    }
}

// ============================================================================
// Operators
// ============================================================================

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

impl From<ast::UnaryOp> for UnaryOp {
    fn from(value: ast::UnaryOp) -> Self {
        match value {
            ast::UnaryOp::Not => UnaryOp::Not,
            ast::UnaryOp::BitNot => UnaryOp::BitNot,
            ast::UnaryOp::Neg => UnaryOp::Neg,
        }
    }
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

impl From<ast::BinaryOp> for BinaryOp {
    fn from(value: ast::BinaryOp) -> Self {
        match value {
            ast::BinaryOp::Add => BinaryOp::Add,
            ast::BinaryOp::Sub => BinaryOp::Sub,
            ast::BinaryOp::Mul => BinaryOp::Mul,
            ast::BinaryOp::Div => BinaryOp::Div,
            ast::BinaryOp::Mod => BinaryOp::Mod,
            ast::BinaryOp::Eq => BinaryOp::Eq,
            ast::BinaryOp::Ne => BinaryOp::Ne,
            ast::BinaryOp::Lt => BinaryOp::Lt,
            ast::BinaryOp::Le => BinaryOp::Le,
            ast::BinaryOp::Gt => BinaryOp::Gt,
            ast::BinaryOp::Ge => BinaryOp::Ge,
            ast::BinaryOp::And => BinaryOp::And,
            ast::BinaryOp::Or => BinaryOp::Or,
            ast::BinaryOp::BitAnd => BinaryOp::BitAnd,
            ast::BinaryOp::BitOr => BinaryOp::BitOr,
            ast::BinaryOp::BitXor => BinaryOp::BitXor,
            ast::BinaryOp::Shl => BinaryOp::Shl,
            ast::BinaryOp::Shr => BinaryOp::Shr,
        }
    }
}

impl BinaryOp {
    /// `== != < <= > >=`: the operators that give a `bool` from two values
    /// of one type.
    #[must_use]
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        )
    }

    /// `&& ||`: the operators over two `bool`s.
    #[must_use]
    pub fn is_logical(self) -> bool {
        matches!(self, BinaryOp::And | BinaryOp::Or)
    }

    /// The operator's spelling.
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

    /// Binding power (precedence level, higher = tighter).
    /// Left-associative for all operators — right side recurses at `prec + 1`.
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

// ============================================================================
// Expression AST
// ============================================================================

/// A Fiducia expression: a node kind together with its source byte range.
///
/// `span` is a half-open interval `[start, end)` into the original source
/// string passed to the top-level parser, present on every node (not just
/// the outermost) so diagnostics can point to the precise sub-expression
/// that caused a type error or validation failure.
#[derive(Debug, Clone)]
pub struct Expr {
    /// The expression's variant and payload.
    pub kind: ExprKind,
    pub ty: Typ,
    /// Byte offset range `[start, end)` in the source string.
    pub span: Range<usize>,
}

impl From<ast::Expr> for Expr {
    fn from(value: ast::Expr) -> Self {
        Expr {
            kind: value.kind.into(),
            ty: Typ::Unknown(InferTy::Unknown),
            span: value.span,
        }
    }
}

/// The variant and payload of an [`Expr`].
#[derive(Debug, Clone)]
pub enum ExprKind {
    /// A literal value.
    Lit(Lit),
    /// A variable reference: `x`.
    Var(String),
    /// A function call: `alias.fn_name(args)`.
    Call(CExpr),
    /// `sizeof(T)` — byte size of type `T`.
    Sizeof(Typ),
    /// Unary operation: `-e`, `!e`, `~e`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// Binary operation: `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left-hand side.
        lhs: Box<Expr>,
        /// Right-hand side.
        rhs: Box<Expr>,
    },
    /// Field access: `expr.field`.
    Field {
        /// The expression being accessed.
        expr: Box<Expr>,
        /// The field name.
        field: String,
    },
    /// An explicit conversion: `expr as T`. Tighter than every binary
    /// operator, looser than unary: `-x as uint` is `(-x) as uint`,
    /// `a + x as uint` is `a + (x as uint)`.
    Cast {
        /// The value converted.
        expr: Box<Expr>,
        /// The type it becomes.
        ty: Typ,
    },
}

impl From<ast::ExprKind> for ExprKind {
    fn from(value: ast::ExprKind) -> Self {
        match value {
            ast::ExprKind::Lit(l) => ExprKind::Lit(l.into()),
            ast::ExprKind::Var(v) => ExprKind::Var(v),
            ast::ExprKind::Call(c) => ExprKind::Call(c.into()),
            ast::ExprKind::Sizeof(t) => ExprKind::Sizeof(t.into()),
            ast::ExprKind::Unary { op, operand } => ExprKind::Unary {
                op: op.into(),
                operand: Box::new((*operand).into()),
            },
            ast::ExprKind::Binary { op, lhs, rhs } => ExprKind::Binary {
                op: op.into(),
                lhs: Box::new((*lhs).into()),
                rhs: Box::new((*rhs).into()),
            },
            ast::ExprKind::Field { expr, field } => ExprKind::Field {
                expr: Box::new((*expr).into()),
                field,
            },
            ast::ExprKind::Cast { expr, ty } => ExprKind::Cast {
                expr: Box::new((*expr).into()),
                ty: ty.into(),
            },
        }
    }
}

// ============================================================================
// Function call expression
// ============================================================================

/// Function call expression: `alias '.' fn_name '(' args ')'`.
///
/// All callables are functions defined in imported C/Pancake files, so the
/// alias is required — there are no local callables. Arguments are
/// parsed as comma-separated expressions.
#[derive(Debug, Clone)]
pub struct CExpr {
    /// Module/import alias prefix (the `as` name from an `import` declaration).
    pub alias: String,
    /// Function name being called.
    pub fn_name: String,
    /// Argument expressions, in order.
    pub args: Vec<Expr>,
    /// Byte span of the whole `alias.fn(args)` call.
    pub span: Range<usize>,
}

impl From<ast::CExpr> for CExpr {
    fn from(value: ast::CExpr) -> Self {
        CExpr {
            alias: value.alias,
            fn_name: value.fn_name,
            args: value.args.iter().map(|e| e.clone().into()).collect(),
            span: value.span,
        }
    }
}
