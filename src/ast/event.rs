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
//!   (receive) or `c!e` (send).
//! - **Hardware interrupt** ([`Event::IEVENT`]): inline atom on the
//!   reserved `irq` channel — `irq?N` (await) or `irq!N` (ack), with
//!   an integer IRQ number.

use std::ops::Range;

use serde::Serialize;

use super::expr::Expr;
use super::phase::{Parsed, Phase};
use super::statement::Statement;
use super::types::Type;

/// An event at a process-prefix use site. Generic over the [`Phase`]:
/// `Event` alone is the parse tree's.
#[derive(Debug, Clone, Serialize)]
#[serde(bound = "")]
pub enum Event<P: Phase = Parsed> {
    /// Computation-event reference: `name` or `name.x.y`. The full
    /// declaration ([`EvtDecl`]) lives in an `Events:` section and is
    /// resolved at validation time.
    CPEvent {
        /// Name of the referenced computation event.
        name: P::Event,
        /// Carrier identifiers passed at the use site. Bare names for
        /// now; will become `Vec<Expr>` once the expression grammar
        /// lands.
        carriers: Vec<P::Var>,
        /// Byte span of the use site, for diagnostics.
        span: Range<usize>,
    },
    /// PD-to-PD channel I/O: `c?x` or `c!e`.
    CMEvent {
        /// Channel name (resolved against `.fis` declarations).
        channel: P::Chan,
        /// Direction and direction-specific payload.
        kind: CommKind<P>,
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

/// Direction of a [`Event::CMEvent`].
#[derive(Debug, Clone, Serialize)]
#[serde(bound = "")]
pub enum CommKind<P: Phase = Parsed> {
    /// `c?x` — receive, binding the value to `x`.
    Recv {
        /// Local variable receiving the value.
        var: P::Binder,
    },
    /// `c!e` — send.
    Send {
        /// Payload expression.
        expr: Expr<P>,
    },
}

/// Direction of an [`Event::IEVENT`].
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum IrqKind {
    /// `irq?N` — await.
    Await,
    /// `irq!N` — acknowledge.
    Ack,
}

/// A computation-event declaration.
///
/// Syntax:
///
/// ```text
/// evt ident carriers? ':' stmt*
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
/// The body ends implicitly at the next top-level keyword (`evt`,
/// `proc`, `import`, `Mapping`, etc.) — no `end` terminator.
/// Single-statement bodies use the `: stmt;` form; multi-statement
/// bodies simply list statements after `:`, one per line.
///
/// ## Example
///
/// ```text
/// evt handle_irq: eth.handle_irq();
///
/// evt handle_packet.|size: int|:
///     local_buf = eth.alloc(size);
///     counter = counter + 1;
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct EvtDecl {
    /// Event name (`snake_case`, lowercase by convention).
    pub name: String,
    /// Carriers in declaration order. Empty for events with no
    /// `.|...|` clause. Each entry is `(type, name)`.
    pub carriers: Vec<(Type, String)>,
    /// Event body — the sequence of assignments and call statements
    /// between `:` and `end`.
    pub body: Vec<Statement>,
    /// Byte span of the declaration in the source.
    pub span: Range<usize>,
}
