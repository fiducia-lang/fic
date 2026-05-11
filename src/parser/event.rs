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

use crate::parser::lexer::{identifier, keyword, reserved, ws};
use crate::parser::{parse_statement, parse_types, PResult};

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
/// Event ident carriers? ':' stmt* 'end'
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
/// ## Variable scope inside a body
///
/// | Kind    | Declared in                           | Writable |
/// |---------|---------------------------------------|----------|
/// | Global  | Top-level of the `.fi` file           | yes      |
/// | Carrier | This event's `.|name: type|` clause   | **no**   |
/// | Local   | Inside the body via `Type name;`      | yes      |
///
/// Name resolution: local → carrier → global.
///
/// ## Example
///
/// ```text
/// Event handle_irq: eth.handle_irq(); end       // no carriers
/// Event handle_packet.|size: int|:              // single carrier
///     int local_buf;
///     local_buf = eth.alloc(size);
///     counter = counter + 1;
/// end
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

/// Parse a single carrier param: `ident ':' type`.
fn carrier_param<'i>(input: &mut &'i str) -> PResult<(Type, String)> {
    let (name, _, ty) = (identifier, (ws, ':', ws), parse_types).parse_next(input)?;
    Ok((ty, name))
}

/// Parse one carrier group: `'.' '|' param (',' param)* '|'`.
fn carrier_group<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    delimited(
        ('.', ws, '|', ws),
        separated(1.., carrier_param, (ws, ',', ws)),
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

/// Parse a computation-event declaration. Use in `Events:` sections.
/// Grammar on [`CompEventDecl`].
pub fn parse_event_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<CompEventDecl> + 'i {
    move |input: &mut &'i str| {
        seq! {
            CompEventDecl {
                _: (ws, reserved(keyword::EVENT), ws),
                name: cut_err(identifier).context(StrContext::Label("event name")),
                carriers: carriers,
                _: cut_err((ws, ':', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
                body: repeat(0.., parse_statement(full_input)),
                _: cut_err((ws, reserved(keyword::END)))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("end"))),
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
pub fn parse<'i>(input: &mut &'i str) -> PResult<Event> {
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
        chan_event.map(Event::CMEvent),
        seq! { Event::CPEvent {
            name: identifier,
            carriers: repeat(0.., preceded((ws, '.', ws), identifier)),
        }},
    ))
    .parse_next(input)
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
///   arithmetic ([`AExpr`](super::expr::AExpr)) or logical
///   ([`LExpr`](super::expr::LExpr)) expression — but never a call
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
    /// `c!e` — send. `expr` is the payload's source text (identifier
    /// or integer literal) until the expression grammar lands.
    Send {
        /// Source-text placeholder for the send payload.
        expr: String,
    },
}

/// Parse an inline channel event. Payload is `ident | int` on both
/// sides — the integer form is a stopgap until the expression grammar
/// lands.
pub fn chan_event<'i>(input: &mut &'i str) -> PResult<CommEvent> {
    seq! { CommEvent {
        channel: identifier,
        _: ws,
        kind: alt(
            (preceded(('?', ws), identifier)
            .map(|var| CommKind::Recv { var }),
            preceded(('!', ws), identifier)
            .map(|expr| CommKind::Send { expr }),
        )),
    }}
    .parse_next(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::PrimitiveType;

    #[test]
    fn test_event_no_carrier_single_call() {
        let input = "Event handle_irq: eth.handle_irq(); end";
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
        let input = "Event send_frame.|pkt: int|: eth.send(); end";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "send_frame");
        assert_eq!(evt.carriers.len(), 1);
        assert_eq!(evt.carriers[0].1, "pkt");
        assert_eq!(evt.carriers[0].0, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_event_multi_carrier_grouped() {
        let input = "Event two.|x: int, y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_carrier_chained() {
        let input = "Event two.|x: int|.|y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_statement_body() {
        let input = "Event handle.|size: int|:
            int local_buf;
            local_buf = eth.alloc();
        end";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 2);
    }

    #[test]
    fn test_event_empty_body() {
        let input = "Event noop: end";
        let mut remaining = input;
        let evt = parse_event_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "noop");
        assert!(evt.body.is_empty());
    }

    #[test]
    fn test_event_missing_end_fails() {
        let input = "Event foo: eth.go();";
        let mut remaining = input;
        assert!(parse_event_decl(input)(&mut remaining).is_err());
    }
}
