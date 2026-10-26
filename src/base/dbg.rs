//! A `dbg` argument, the same in every layer after resolution but for the
//! expression it holds.

use serde::Serialize;

/// A `dbg` argument: a text literal, or an expression of the layer's.
#[derive(Debug, Clone, Serialize)]
pub enum DbgArg<E> {
    /// A text literal.
    Text(String),
    /// An expression.
    Expr(E),
}
