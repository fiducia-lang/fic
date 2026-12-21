//! Event AST nodes for the Fiducia language.
//!
//! An *event* is one atomic step in a process — what appears on the
//! left of `->` in a CSP-style prefix. `CoreFi` (paper §4.2) has three
//! kinds, all atomic from the process algebra's point of view:
//!
//! - **Computation event** ([`Event::CPEvent`]): a named block of
//!   assignments and external calls, declared at the top level of a
//!   `.fi` file and referenced from a process by `name` or `name.x.y`
//!   (carriers).
//! - **Channel event** ([`Event::CMEvent`]): inline PD-to-PD I/O — `c?x`
//!   (receive) or `c!e` (send) on a buffered channel, `c?` or `c!` on an
//!   unbuffered one, which carries no value.
//! - **Hardware interrupt** ([`Event::IEVENT`]): inline atom on the
//!   reserved `irq` channel — `irq?N` (await) or `irq!N` (ack), with
//!   an integer IRQ number.

use std::ops::Range;

use serde::Serialize;

use crate::ast;
use crate::tyast::Lit;
use crate::typ::scope::Scope;
use crate::typ::typ::Typ;

use super::expr::Expr;
use super::statement::Statement;

/// An event at a process-prefix use site.
#[derive(Debug, Clone)]
pub enum Event {
    /// Computation-event reference: `name` or `name.x.y`. The full
    /// declaration ([`EvtDecl`]) lives in an `Events:` section and is
    /// resolved at validation time.
    CPEvent {
        /// Name of the referenced computation event.
        name: String,
        /// Carrier identifiers passed at the use site. Bare names for
        /// now; will become `Vec<Expr>` once the expression grammar
        /// lands.
        carriers: Vec<Expr>,
        /// Byte span of the use site, for diagnostics.
        span: Range<usize>,
    },
    /// PD-to-PD channel I/O: `c?x` or `c!e`, `c?` or `c!`.
    CMEvent {
        /// Channel name (resolved against `.fis` declarations).
        channel: String,
        /// Direction and direction-specific payload.
        kind: CommKind,
        /// Byte span of the use site, for diagnostics.
        span: Range<usize>,
    },
    /// Hardware interrupt on the reserved `irq` channel: `irq?N` /
    /// `irq!N` with an integer IRQ number.
    IEVENT {
        /// IRQ number.
        irq: u32,
        /// Direction.
        kind: IrqKind,
    },
}

impl From<ast::Event> for Event {
    fn from(value: ast::Event) -> Self {
        match value {
            ast::Event::CMEvent {
                channel,
                kind,
                span,
            } => Event::CMEvent {
                channel,
                kind: kind.into(),
                span,
            },
            ast::Event::IEVENT { irq, kind } => Event::IEVENT {
                irq,
                kind: kind.into(),
            },
            ast::Event::CPEvent {
                name,
                carriers,
                span,
            } => Event::CPEvent {
                name,
                carriers: carriers
                    .iter()
                    .map(|a| Expr {
                        kind: super::ExprKind::Lit(Lit::Bool(true)),
                        ty: Typ::Bool,
                        span: Range { start: 0, end: 0 },
                    })
                    .collect(), // TODO!: FIX!!!
                span,
            },
        }
    }
}

/// Direction of a [`Event::CMEvent`].
#[derive(Debug, Clone)]
pub enum CommKind {
    /// `c?x` — receive, binding the value to `x`; `c?` receives none.
    Recv {
        /// Local variable receiving the value, if any.
        var: Option<String>,
    },
    /// `c!e` — send; `c!` sends none.
    Send {
        /// Payload expression, if any.
        expr: Option<Expr>,
    },
}

impl From<ast::CommKind> for CommKind {
    fn from(value: ast::CommKind) -> Self {
        match value {
            ast::CommKind::Send { expr } => CommKind::Send {
                expr: expr.map(|e| e.into()),
            },
            ast::CommKind::Recv { var } => CommKind::Recv { var },
        }
    }
}

/// Direction of an [`Event::IEVENT`].
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum IrqKind {
    /// `irq?N` — await.
    Await,
    /// `irq!N` — acknowledge.
    Ack,
}

impl From<ast::IrqKind> for IrqKind {
    fn from(value: ast::IrqKind) -> Self {
        match value {
            ast::IrqKind::Ack => IrqKind::Ack,
            ast::IrqKind::Await => IrqKind::Await,
        }
    }
}

/// A computation-event declaration.
///
/// Syntax:
///
/// ```text
/// evt ident carriers? ':' (stmt | '{' stmt* '}')
/// carriers ::= ('.' '|' param (',' param)* '|')+
/// param    ::= ident ':' type
/// ```
///
/// Carriers are read-only inputs supplied by the invoking process.
/// Multiple carriers may be grouped (`.|x: int, y: int|`) or chained
/// (`.|x: int|.|y: int|`); both forms are equivalent. Names follow
/// `snake_case` convention (lowercase first letter), distinguishing
/// events visually from sub-processes.
///
/// The body is one statement (`: stmt;`) or any number in braces.
///
/// ## Example
///
/// ```text
/// evt handle_irq: eth.handle_irq();
///
/// evt handle_packet.|size: int|: {
///     local_buf = eth.alloc(size);
///     counter = counter + 1;
/// }
/// ```
///
/// Language reference: [Event Declarations](https://fiducia-lang.github.io/docs/lang-spec/items/event-blocks.html).
#[derive(Debug, Clone)]
pub struct EvtDecl {
    /// Event name (`snake_case`, lowercase by convention).
    pub name: String,
    /// Carriers in declaration order. Empty for events with no
    /// `.|...|` clause. Each entry is `(type, name)`.
    pub carriers: Vec<(Typ, String)>,
    /// Event body: the statements after the `:`.
    pub body: Vec<Statement>,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}

impl From<ast::EvtDecl> for EvtDecl {
    fn from(value: ast::EvtDecl) -> Self {
        EvtDecl {
            name: value.name,
            carriers: value
                .carriers
                .iter()
                .map(|a| (a.0.clone().into(), a.1.clone()))
                .collect(),
            body: value.body.iter().map(|s| s.clone().into()).collect(),
            span: value.span,
        }
    }
}
