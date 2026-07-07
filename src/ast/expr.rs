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

use std::ops::Range;

use serde::Serialize;

use super::types::Type;

// ============================================================================
// Span wrapper
// ============================================================================

/// A node together with its source byte range.
///
/// `span` is a half-open interval `[start, end)` into the original source
/// string passed to the top-level parser. Every `Expr` node produced by
/// [`crate::parser::expr::parse`] is wrapped in `Spanned` so that
/// diagnostics can point to the precise sub-expression that caused a type
/// error or validation failure.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spanned<T> {
    /// The AST node.
    pub node: T,
    /// Byte offset range `[start, end)` in the source string.
    pub span: Range<usize>,
}

/// A heap-allocated spanned expression — the recursive child type used in
/// `Expr::Unary` and `Expr::Binary`.
///
/// Written as `Box<Spanned<Expr>>` but aliased here to reduce angle-bracket
/// noise at every recursive site.
pub type SExpr = Box<Spanned<Expr>>;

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

/// A Fiducia expression.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Expr {
    /// A literal value.
    Lit(Lit),
    /// A variable reference: `x`.
    Var(String),
    /// A function call: `alias.fn_name(args)`.
    Call(CExpr),
    /// `sizeof(T)` — byte size of type `T`.
    Sizeof(Type),
    /// Unary operation: `-e`, `!e`, `~e`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Operand (heap-allocated, spanned).
        operand: SExpr,
    },
    /// Binary operation: `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left-hand side (heap-allocated, spanned).
        lhs: SExpr,
        /// Right-hand side (heap-allocated, spanned).
        rhs: SExpr,
    },
    /// Field access: `expr.field`.
    Field {
        /// The expression being accessed.
        expr: SExpr,
        /// The field name.
        field: String,
    },
}

// ============================================================================
// Function call expression
// ============================================================================

/// Function call expression: `alias '.' fn_name '(' args ')'`.
///
/// All callables are functions defined in imported C/Rust files, so the
/// alias is required — there are no local callables. Arguments are
/// parsed as comma-separated expressions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CExpr {
    /// Module/import alias prefix (the `as` name from an `import` declaration).
    pub alias: String,
    /// Function name being called.
    pub fn_name: String,
    /// Argument expressions, in order.
    pub args: Vec<Expr>,
}
