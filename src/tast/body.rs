//! Process and event bodies, typed, and their variables. The shapes are
//! `rast`'s: a body's scope rules were settled there, and a backend
//! reading `rast::Proc` reads `Proc` the same way.

use std::ops::Range;

use serde::Serialize;

use crate::ast::IrqKind;
use crate::error::Diagnostic;
use crate::rast::{self, ChanId, EventId, LocalId, LocalKind, ProcId, VarRef};

use super::expr::{call, expr, Call, Expr};
use super::fold::{all_constants, constants};
use super::scope::Scope;
use super::ty::Ty;

/// A variable of one body.
#[derive(Debug, Clone, Serialize)]
pub struct Local {
    /// Its name.
    pub name: String,
    /// Its type: as declared, or for a receive binder its channel's
    /// payload.
    pub ty: Ty,
    /// What declared it.
    pub kind: LocalKind,
    /// Byte span of the declaration.
    pub span: Range<usize>,
}

/// A process term.
#[derive(Debug, Clone, Serialize)]
pub enum Proc {
    /// Successful termination.
    Skip,
    /// Divergence.
    Div,
    /// `c -> ρ`.
    Prefix(Event, Box<Proc>),
    /// `ρ₁ ; ... ; ρₙ`.
    Seq(Vec<Proc>),
    /// `ρ₁ [] ... [] ρₙ`, with an optional `default` arm.
    Choice {
        /// The branches.
        branches: Vec<Proc>,
        /// The fallback when no branch's guard holds.
        default: Option<Box<Proc>>,
    },
    /// `[g] ρ`; the guard is `bool`.
    Guard(Expr, Box<Proc>),
    /// `Name(args)`: a reference to a process of the same program, each
    /// argument of its parameter's type.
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
pub enum Event {
    /// A computation event `e` or `e.x.y`, each carrier of its declared
    /// type.
    Comp {
        /// The event.
        event: EventId,
        /// The carriers passed at the use, one per declared carrier.
        carriers: Vec<VarRef>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// A channel event.
    Comm(Comm),
    /// `irq?N` / `irq!N`.
    Irq {
        /// The IRQ number.
        irq: u32,
        /// Await or acknowledge.
        kind: IrqKind,
    },
}

/// A channel event, at an end of the channel this program holds.
#[derive(Debug, Clone, Serialize)]
pub enum Comm {
    /// `c!e`, the payload of `Σ(c)`.
    Send {
        /// The channel.
        chan: ChanId,
        /// The payload.
        expr: Expr,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `c?x`, the binder of `Σ(c)`.
    Recv {
        /// The channel.
        chan: ChanId,
        /// The binder, an entry of the process's `locals`.
        binder: LocalId,
        /// Byte span of the use.
        span: Range<usize>,
    },
}

/// An event statement.
#[derive(Debug, Clone, Serialize)]
pub enum Stmt {
    /// `x: T;`: declares the local.
    Decl(LocalId),
    /// `x = e;`, the value of the variable's type.
    Assign {
        /// The variable written.
        target: VarRef,
        /// The value.
        rhs: Expr,
        /// Byte span of the statement.
        span: Range<usize>,
    },
    /// `alias.f(args);`, its value unused.
    Call(Call),
}

/// Type an event's statements: an assignment's value takes the variable's
/// type, a call statement needs no value; the constant parts of each are
/// folded in their types. `None` when one does not type.
pub(super) fn statements(
    stmts: &[rast::Stmt],
    cx: &Scope<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Stmt>> {
    let mut out = Vec::with_capacity(stmts.len());
    let mut ok = true;
    for s in stmts {
        match s {
            rast::Stmt::Decl(id) => out.push(Stmt::Decl(*id)),
            rast::Stmt::Assign { target, rhs, span } => {
                let ty = cx.var(*target).expect("a body's variable is typed").clone();
                let at = cx.at(&format!("assignment to '{}': ", cx.var_name(*target)));
                match expr(rhs, Some(&ty), &at, errors) {
                    Some(rhs) if constants(&rhs, &at, errors) => out.push(Stmt::Assign {
                        target: *target,
                        rhs,
                        span: span.clone(),
                    }),
                    _ => ok = false,
                }
            }
            rast::Stmt::Call(e) => {
                let rast::ExprKind::Call { callee, args } = &e.kind else {
                    unreachable!("a call statement is a call")
                };
                match call(callee, args, None, false, &e.span, cx, errors) {
                    Some(c) if all_constants(&c.args, cx, errors) => out.push(Stmt::Call(c)),
                    _ => ok = false,
                }
            }
        }
    }
    ok.then_some(out)
}
