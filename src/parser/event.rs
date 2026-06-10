//! Parser for Fiducia events.
//!
//! An *event* is one atomic step in a process — what appears on the
//! left of `->` in a CSP-style prefix. `CoreFi` (paper §4.2) has three
//! kinds, all atomic from the process algebra's point of view:
//!
//! - **Computation event** ([`CompEventDecl`] / [`Event::CPEvent`]):
//!   a named block of assignments and external calls, declared at
//!   the top level of a `.fi` file and referenced from a process by
//!   `name` or `name.x.y` (carriers).
//! - **Channel event** ([`CommEvent`] / [`Event::CMEvent`]): inline
//!   PD-to-PD I/O — `c?x` (receive) or `c!e` (send).
//! - **Hardware interrupt** ([`Event::IRQEvent`]): inline atom on the
//!   reserved `irq` channel — `irq?N` (await) or `irq!N` (ack), with
//!   an integer IRQ number.

use serde::Serialize;
use winnow::ascii::digit1;
use winnow::combinator::{alt, cut_err, delimited, preceded, repeat, separated, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::parser::expr::{parse as parse_expr, Expr};
use crate::parser::lexer::{identifier, keyword, reserved, ws};
use crate::parser::{parse_statement, typed_param, PResult};

use super::statement::Statement;
use super::types::Type;

/// An event at a process-prefix use site.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum Event {
    /// Computation-event reference: `name` or `name.x.y`. The full
    /// declaration ([`CompEventDecl`]) lives in an `Events:` section
    /// and is resolved at validation time.
    CPEvent {
        /// Name of the referenced computation event.
        name: String,
        /// Carrier identifiers passed at the use site. Bare names for
        /// now; will become `Vec<Expr>` once the expression grammar
        /// lands.
        carriers: Vec<String>,
    },
    /// PD-to-PD channel I/O: `c?x` or `c!e`.
    CMEvent(CommEvent),
    /// Hardware interrupt on the reserved `irq` channel: `irq?N` /
    /// `irq!N` with an integer IRQ number.
    IRQEvent {
        /// IRQ number.
        irq: u32,
        /// Direction.
        kind: IrqKind,
    },
}

/// Direction of an [`Event::IRQEvent`].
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
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CompEventDecl {
    /// Event name (`snake_case`, lowercase by convention).
    pub name: String,
    /// Carriers in declaration order. Empty for events with no
    /// `.|...|` clause. Each entry is `(type, name)`.
    pub carriers: Vec<(Type, String)>,
    /// Event body — the sequence of assignments and call statements
    /// between `:` and `end`.
    pub body: Vec<Statement>,
}

/// Parse one carrier group: `'.' '|' param (',' param)* '|'`.
fn carrier_group<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    delimited(
        ('.', ws, '|', ws),
        separated(1.., typed_param, (ws, ',', ws)),
        (ws, '|'),
    )
    .parse_next(input)
}

/// Parse zero or more chained carrier groups, flattening into one Vec.
fn carriers<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    repeat(0.., preceded(ws, carrier_group))
        .map(|groups: Vec<Vec<(Type, String)>>| groups.into_iter().flatten().collect())
        .parse_next(input)
}

/// Parse a flat computation-event declaration: `'evt' ident carriers? ':' stmt*`.
///
/// The body ends implicitly when [`parse_statement`] can no longer match —
/// at the next top-level keyword or end of file.
pub fn parse_event_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<CompEventDecl> + 'i {
    move |input: &mut &'i str| {
        seq! {
            CompEventDecl {
                _: (ws, reserved(keyword::EVT), ws),
                name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("event name")),
                carriers: carriers,
                _: cut_err((ws, ':', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
                body: repeat(0.., parse_statement(full_input)),
            }
        }
        .parse_next(input)
    }
}

/// Parse an [`Event`] — the LHS of a process prefix.
///
/// Dispatches on syntactic shape: `irq?N` / `irq!N` → [`Event::IRQEvent`];
/// `c?x` / `c!e` → [`Event::CMEvent`]; `name.x.y` → [`Event::CPEvent`].
/// Sub-process calls (`Name(args)`) are handled by process.rs — they
/// are a process-level concept with deliberately distinct syntax.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Event> + 'i {
    move |input: &mut &'i str| {
        alt((
            seq! { Event::IRQEvent {
                _: (reserved(keyword::IRQ), ws),
                kind: alt((
                    '?'.value(IrqKind::Await),
                    '!'.value(IrqKind::Ack),
                )),
                _: ws,
                irq: cut_err(digit1.try_map(|s: &str| s.parse::<u32>()))
                    .context(StrContext::Label("IRQ number"))
                    .context(StrContext::Expected(StrContextValue::Description(
                        "integer literal",
                    ))),
            }},
            chan_event(full_input).map(Event::CMEvent),
            seq! { Event::CPEvent {
                name: identifier.map(str::to_string),
                carriers: repeat(0.., preceded((ws, '.', ws), identifier.map(str::to_string))),
            }},
        ))
        .parse_next(input)
    }
}

/// A PD-to-PD channel event — `c?x` (receive) or `c!e` (send).
///
/// Syntax: `ident '?' ident` for receive, `ident '!' expr` for send.
/// The channel name is resolved by the validator against the `.fis`
/// declarations.
///
/// ## Design restrictions
///
/// - **No selective receive.** The RHS of `?` is always a single
///   identifier (a binder), never a value pattern like `c?ACK`.
///   Selective receive can deadlock if no sender produces the matching
///   value, which conflicts with `CoreFi`'s deadlock-freedom story
///   (paper §4.1 Wf1). Recover the pattern by binding then guarding:
///   `c?msg -> [msg == ACK] handle_ack -> ... [] [msg == NACK] ...`.
/// - **Send payload excludes `CExpr`.** `e` may be a literal, variable,
///   arithmetic or boolean [`Expr`](super::expr::Expr) — but never a call
///   ([`CExpr`](super::expr::CExpr)). External calls belong inside
///   computation events, keeping channel events as pure communication
///   atoms in the LTS. Bind in a computation event first, then send
///   the bound variable.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommEvent {
    /// Channel name (resolved against `.fis` declarations).
    pub channel: String,
    /// Direction and direction-specific payload.
    pub kind: CommKind,
}

/// Direction of a [`CommEvent`].
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum CommKind {
    /// `c?x` — receive, binding the value to `x`.
    Recv {
        /// Local variable receiving the value.
        var: String,
    },
    /// `c!e` — send.
    Send {
        /// Payload expression.
        expr: Expr,
    },
}

/// Parse an inline channel event: `c?x` (receive) or `c!e` (send).
pub fn chan_event<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CommEvent> + 'i {
    move |input: &mut &'i str| {
        seq! { CommEvent {
            channel: identifier.map(str::to_string),
            _: ws,
            kind: alt((
                preceded(('?', ws), identifier)
                    .map(|var| CommKind::Recv { var: var.to_string() }),
                preceded(('!', ws), parse_expr(full_input)).map(|expr| CommKind::Send { expr }),
            )),
        }}
        .parse_next(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::PrimitiveType;

    #[test]
    fn test_event_no_carrier_single_call() {
        let input = "evt handle_irq: eth.handle_irq();";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "handle_irq");
        assert!(evt.carriers.is_empty());
        assert_eq!(evt.body.len(), 1);
        match &evt.body[0] {
            Statement::Call(c) => {
                assert_eq!(c.alias, "eth");
                assert_eq!(c.fn_name, "handle_irq");
            }
            _ => panic!("expected Statement::Call"),
        }
    }

    #[test]
    fn test_event_single_carrier_grouped() {
        let input = "evt send_frame.|pkt: int|: eth.send();";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "send_frame");
        assert_eq!(evt.carriers.len(), 1);
        assert_eq!(evt.carriers[0].1, "pkt");
        assert_eq!(evt.carriers[0].0, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_event_multi_carrier_grouped() {
        let input = "evt two.|x: int, y: int|: eth.go();";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_carrier_chained() {
        let input = "evt two.|x: int|.|y: int|: eth.go();";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_statement_body() {
        let input = "evt handle.|size: int|:
            local_buf: int;
            local_buf = eth.alloc();
        ";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 2);
    }

    #[test]
    fn test_event_empty_body() {
        // evt with no statements: body is empty, nothing to consume
        let input = "evt noop: ";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "noop");
        assert!(evt.body.is_empty());
    }
}
