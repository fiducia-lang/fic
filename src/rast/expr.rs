//! Expressions, resolved: a variable is the declaration it denotes, a call
//! the foreign function it reaches, `m.vaddr` the mapping.
//!
//! A struct field stays a name: choosing it needs the base's type, which
//! is `tast`'s (as rustc resolves fields in typeck).

use std::ops::Range;

use serde::Serialize;

use crate::ast::{BinaryOp, Lit, UnaryOp};

use super::id::{ConstId, GlobalId, ImportId, LocalId, MappingId, ModuleId};
use super::TypeRef;

/// An expression.
#[derive(Debug, Clone, Serialize)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// The expression forms.
#[derive(Debug, Clone, Serialize)]
pub enum ExprKind {
    /// A literal.
    Lit(Lit),
    /// A variable or const.
    Var(VarRef),
    /// `m.vaddr`: a mapping's virtual address, the only way a mapping is a
    /// value.
    Vaddr(MappingId),
    /// `alias.f(args)`.
    Call {
        /// What is called.
        callee: Callee,
        /// Arguments, in order.
        args: Vec<Expr>,
    },
    /// `sizeof(T)`.
    Sizeof(TypeRef),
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
    /// `base.name` on a struct value.
    Field {
        /// The struct value.
        base: Box<Expr>,
        /// The field, by name until `tast`.
        name: String,
    },
}

/// What a variable name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarRef {
    /// A variable of the enclosing process or event body.
    Local(LocalId),
    /// A global of the enclosing program.
    Global(GlobalId),
    /// A system const.
    Const(ConstId),
}

/// What a call reaches.
#[derive(Debug, Clone, Serialize)]
pub enum Callee {
    /// A function fic has read.
    Foreign(ForeignFnRef),
    /// A function of an import whose language fic does not read yet: the
    /// alias is known, the function is not.
    Unread {
        /// The import.
        import: ImportId,
        /// The function's name as written.
        name: String,
    },
}

/// A foreign function: its file, and its position in that file's
/// [`ForeignModule::ffi`](crate::foreign::ForeignModule::ffi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ForeignFnRef {
    /// The imported file.
    pub module: ModuleId,
    /// Index into the file's functions.
    pub index: u32,
}
