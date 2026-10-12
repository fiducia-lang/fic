//! Expressions, typed: every node carries its type, a field is its index
//! and offset in the struct, `sizeof` its value.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::rast::{Callee, MappingId, VarRef};

use super::ty::Ty;

/// An expression.
#[derive(Debug, Clone, Serialize)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Its type.
    pub ty: Ty,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// The expression forms.
#[derive(Debug, Clone, Serialize)]
pub enum ExprKind {
    /// A literal, of the node's type.
    Lit(Lit),
    /// A variable or const.
    Var(VarRef),
    /// `m.vaddr`: a mapping's virtual address, `Addr(its region)`.
    Vaddr(MappingId),
    /// `m.paddr`: the physical address of a mapping's region, `Address`.
    Paddr(MappingId),
    /// `alias.f(args)` with a value: `ret` is the node's type.
    Call(Call),
    /// `sizeof(T)`, folded.
    Sizeof {
        /// The type measured.
        ty: Ty,
        /// Its size in bytes.
        size: u64,
    },
    /// `-e`, `!e`, `~e`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left-hand side.
        lhs: Box<Expr>,
        /// Right-hand side.
        rhs: Box<Expr>,
    },
    /// `base.f` on a struct value.
    Field {
        /// The struct value.
        base: Box<Expr>,
        /// The field's index in the struct's `fields`.
        field: u32,
        /// The field's byte offset in the struct.
        offset: u64,
    },
}

/// `alias.f(args)`.
#[derive(Debug, Clone, Serialize)]
pub struct Call {
    /// What is called.
    pub callee: Callee,
    /// Arguments, in order.
    pub args: Vec<Expr>,
    /// The result type; `None` for a call in statement position of a
    /// procedure, or of a function fic has no signature for.
    pub ret: Option<Ty>,
    /// Byte span of the call.
    pub span: Range<usize>,
}
