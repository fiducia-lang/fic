//! Parser for Fiducia events.
//!
//! An *event* is one atomic step in a process — what appears on the
//! left of `->` in a CSP-style prefix. See [`crate::ast::event`] for the
//! AST node documentation.

use std::ops::Range;

use winnow::ascii::digit1;
use winnow::combinator::{alt, cut_err, delimited, not, opt, preceded, repeat, separated, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::ast::{CommKind, Event, EvtDecl, IrqKind, Statement, Type};
use crate::parser::expr::parse as parse_expr;
use crate::parser::lexer::{identifier, keyword, reserved, ws, Input};
use crate::parser::{parse_statement, typed_param, PResult};

/// Parse one carrier group: `'.' '|' param (',' param)* '|'`.
fn carrier_group(input: &mut Input<'_>) -> PResult<Vec<(Type, String)>> {
    delimited(
        ('.', ws, '|', ws),
        separated(1.., typed_param, (ws, ',', ws)),
        (ws, '|'),
    )
    .parse_next(input)
}

/// Parse zero or more chained carrier groups, flattening into one Vec.
fn carriers(input: &mut Input<'_>) -> PResult<Vec<(Type, String)>> {
    repeat(0.., preceded(ws, carrier_group))
        .map(|groups: Vec<Vec<(Type, String)>>| groups.into_iter().flatten().collect())
        .parse_next(input)
}

/// Parse a computation-event declaration: `'evt' ident carriers? ':' body`,
/// the body one statement or `'{' stmt* '}'`. Either way it ends where it
/// says, so a declaration after it is never read as part of it.
pub fn parse_evt_decl(input: &mut Input<'_>) -> PResult<EvtDecl> {
    let (mut decl, span) = seq! {
        EvtDecl {
            _: (ws, reserved(keyword::EVT), ws),
            name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("event name")),
            carriers: carriers,
            _: cut_err((ws, ':', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
            body: cut_err(body).context(StrContext::Expected(StrContextValue::Description(
                "a statement, or `{ … }` for several",
            ))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

/// An event's body: one statement, or any number in braces.
fn body(input: &mut Input<'_>) -> PResult<Vec<Statement>> {
    alt((
        delimited(
            (ws, '{'),
            repeat(0.., parse_statement),
            cut_err((ws, '}')).context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
        ),
        parse_statement.map(|s| vec![s]),
    ))
    .parse_next(input)
}

/// Parse an [`Event`] — the LHS of a process prefix.
///
/// Dispatches on syntactic shape: `irq?N` / `irq!N` / `kick!N` → [`Event::IEVENT`];
/// `c?x` / `c!e` / `c?` / `c!` → [`Event::CMEvent`]; `name.x.y` → [`Event::CPEvent`].
/// Sub-process calls (`Name(args)`) are handled by process.rs — they
/// are a process-level concept with deliberately distinct syntax.
pub fn parse(input: &mut Input<'_>) -> PResult<Event> {
    alt((
        seq! { Event::IEVENT {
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
        seq! { Event::IEVENT {
            _: (reserved(keyword::KICK), ws, '!', ws),
            kind: "".value(IrqKind::Kick),
            irq: cut_err(digit1.try_map(|s: &str| s.parse::<u32>()))
                .context(StrContext::Label("queue number"))
                .context(StrContext::Expected(StrContextValue::Description(
                    "integer literal",
                ))),
        }},
        seq! { Event::CMEvent {
            channel: identifier.map(str::to_string),
            _: ws,
            kind: alt((
                preceded(('?', ws), opt(identifier))
                    .map(|var| CommKind::Recv { var: var.map(str::to_string) }),
                // `c! -> P`: the arrow's `-` starts no negation.
                preceded(('!', ws), opt(preceded(not("->"), parse_expr)))
                    .map(|expr| CommKind::Send { expr }),
            )),
            span: "".value(0..0usize),
        }}
        .with_span()
        .map(spanned),
        seq! { Event::CPEvent {
            name: identifier.map(str::to_string),
            carriers: repeat(0.., preceded((ws, '.', ws), identifier.map(str::to_string))),
            span: "".value(0..0usize),
        }}
        .with_span()
        .map(spanned),
    ))
    .parse_next(input)
}

/// Store the span `with_span()` measured into the event.
fn spanned((mut event, at): (Event, Range<usize>)) -> Event {
    match &mut event {
        Event::CPEvent { span, .. } | Event::CMEvent { span, .. } => *span = at,
        Event::IEVENT { .. } => {}
    }
    event
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{PrimitiveType, Statement};
    use winnow::stream::LocatingSlice;

    #[test]
    fn test_event_no_carrier_single_call() {
        let input = "evt handle_irq: eth.handle_irq();";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.name, "handle_irq");
        assert!(evt.carriers.is_empty(), "{:?}", evt.carriers);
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
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.name, "send_frame");
        assert_eq!(evt.carriers.len(), 1);
        assert_eq!(evt.carriers[0].1, "pkt");
        assert_eq!(evt.carriers[0].0, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_event_multi_carrier_grouped() {
        let input = "evt two.|x: int, y: int|: eth.go();";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_carrier_chained() {
        let input = "evt two.|x: int|.|y: int|: eth.go();";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.carriers.len(), 2);
        assert_eq!(evt.carriers[0].1, "x");
        assert_eq!(evt.carriers[1].1, "y");
    }

    #[test]
    fn test_event_multi_statement_body() {
        let input = "evt handle.|size: int|: {
            local_buf: int;
            local_buf = eth.alloc();
        }";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 2);
    }

    #[test]
    fn test_event_empty_body() {
        let input = "evt noop: {}";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.name, "noop");
        assert!(evt.body.is_empty());
        // Without braces, a body is exactly one statement.
        assert!(parse_evt_decl(&mut LocatingSlice::new("evt noop: ")).is_err());
    }

    #[test]
    fn an_unbraced_body_ends_at_its_statement() {
        let input = "evt a: x = 1;\ng: int;";
        let mut remaining = LocatingSlice::new(input);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 1);
        assert_eq!(remaining.trim(), "g: int;");
    }

    #[test]
    fn a_braced_body_needs_its_closing_brace() {
        assert!(parse_evt_decl(&mut LocatingSlice::new("evt a: { x = 1;")).is_err());
    }

    #[test]
    fn test_event_span_bounds() {
        let src = "evt handle_irq: eth.handle_irq();";
        let mut remaining = LocatingSlice::new(src);
        let evt = parse_evt_decl(&mut remaining).unwrap();
        assert_eq!(&src[evt.span.clone()], src);
    }
    #[test]
    fn a_kick_is_a_signal_to_the_device() {
        let mut input = LocatingSlice::new("kick!1");
        let event = parse(&mut input).unwrap();
        assert!(matches!(
            event,
            Event::IEVENT {
                irq: 1,
                kind: IrqKind::Kick
            }
        ));
        // It carries nothing, and it is not awaited.
        assert!(parse(&mut LocatingSlice::new("kick?1")).is_err());
    }
}
