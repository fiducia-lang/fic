//! Process and event bodies, resolved, and their variables.
//!
//! Each body owns one table of its variables, [`Local`]s indexed by
//! `LocalId`: a process's parameters, `x: T;` locals and receive binders;
//! an event's carriers and locals. A use refers to its entry, so a backend
//! allocates one slot per entry, and two variables of one name in
//! different scopes are two entries.

use std::ops::Range;

use serde::Serialize;

use crate::ast::IrqKind;

use super::id::{ChanId, EventId, LocalId, ProcId};
use super::{Expr, TypeRef, VarRef};

/// A variable of one body.
#[derive(Debug, Clone, Serialize)]
pub struct Local {
    /// Its name.
    pub name: String,
    /// Its declared type; `None` for a receive binder, which takes its
    /// channel's payload type in `tast`.
    pub ty: Option<TypeRef>,
    /// What declared it.
    pub kind: LocalKind,
    /// Byte span of the declaration.
    pub span: Range<usize>,
}

/// What declared a [`Local`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LocalKind {
    /// A process parameter, in scope for the whole body; read-only.
    Param,
    /// A process `x: T;`, in scope from there to the end of its sequence.
    Decl,
    /// A receive binder `c?x`, in scope for the prefix's continuation.
    Binder {
        /// The channel received on.
        chan: ChanId,
    },
    /// An event carrier, in scope for the whole event; read-only.
    Carrier,
    /// An event `x: T;`, in scope from there to the end of the event.
    EventDecl,
}

/// A process term.
#[derive(Debug, Clone, Serialize)]
pub enum Proc {
    /// Successful termination.
    Skip,
    /// Divergence.
    Div,
    /// `c -> ρ`.
    Prefix(Comm, Box<Proc>),
    /// `ρ₁ ; ... ; ρₙ`.
    Seq(Vec<Proc>),
    /// `ρ₁ [] ... [] ρₙ`, with an optional `default` arm.
    Choice {
        /// The branches.
        branches: Vec<Proc>,
        /// The fallback when no branch's guard holds.
        default: Option<Box<Proc>>,
    },
    /// `[g] ρ`.
    Guard(Expr, Box<Proc>),
    /// `Name(args)`: a reference to a process of the same program.
    Ref {
        /// The process.
        process: ProcId,
        /// The arguments, one per parameter.
        args: Vec<VarRef>,
        /// Byte span of the reference.
        span: Range<usize>,
    },
    /// `x: T;`: declares the local.
    Decl(LocalId),
}

/// The event a prefix fires.
#[derive(Debug, Clone, Serialize)]
pub enum Comm {
    /// A computation event `e(args)`.
    Event {
        /// The event.
        event: EventId,
        /// The arguments, one per carrier.
        args: Vec<VarRef>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `c!e`.
    Send {
        /// The channel.
        chan: ChanId,
        /// The payload.
        expr: Expr,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `c?x`.
    Recv {
        /// The channel.
        chan: ChanId,
        /// The binder, an entry of the process's `locals`.
        binder: LocalId,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `irq?N` / `irq!N`.
    Irq {
        /// The IRQ number.
        irq: u32,
        /// Await or acknowledge.
        kind: IrqKind,
    },
}

/// An event statement.
#[derive(Debug, Clone, Serialize)]
pub enum Stmt {
    /// `x: T;`: declares the local.
    Decl(LocalId),
    /// `x = e;`.
    Assign {
        /// The variable written.
        target: VarRef,
        /// The value.
        rhs: Expr,
        /// Byte span of the statement.
        span: Range<usize>,
    },
    /// `alias.f(args);`, an [`ExprKind::Call`](super::ExprKind::Call).
    Call(Expr),
}
