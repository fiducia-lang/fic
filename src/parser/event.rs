//! Parser for Fiducia events.
//!
//! An *event* is the basic building block of a process — an atomic step
//! that participates in the alphabet over which processes are composed.
//! Following the CoreFi paper (§4.2), events come in two kinds:
//!
//! - **Computation events** ([`EventDecl`]) — *named, declared* blocks
//!   of assignments and external function calls. They read and write
//!   memory accessible within the protection domain (globals, carriers,
//!   locals) and have no return value. Declared at the top level of the
//!   `.fi` file with the `Event` keyword and referenced by name from a
//!   process.
//!
//! - **Channel events** ([`ChannelEvent`]) — *inline, undeclared*
//!   communication atoms that appear directly within a process
//!   expression. The two CSP-style I/O operations are receive (`c?x`)
//!   and send (`c!e`); the parser sees only a name, an arrow, and a
//!   target. Whether the name resolves to a real channel, the IRQ
//!   pseudo-channel, or nothing at all is a *validation* concern — the
//!   parser doesn't reach into the `.fis` file to decide.
//!
//! Both kinds are atomic from the process algebra's point of view: a
//! process either performs the event or it does not, with no observable
//! intermediate state. Computation events package an internal sequence
//! of statements as one such atom; channel events package one
//! communication step as one atom.

use serde::Serialize;
use winnow::Parser;
use winnow::combinator::{cut_err, preceded, repeat, separated};
use winnow::error::{StrContext, StrContextValue};

use crate::parser::lexer::{identifier, keyword, reserved, ws};
use crate::parser::{parse_statement, parse_types, PResult};

use super::statement::Statement;
use super::types::Type;

/// A *computation event* declaration.
///
/// The `Event` form: a named, atomic step of computation in a protection
/// domain — a sequence of assignments and external function calls that
/// reads and writes memory accessible within the PD. Events execute when
/// triggered from a process, producing side effects such as message
/// sends, global state changes, or memory manipulation via imported C /
/// Rust functions. Events have no return value, and they cannot call or
/// observe other events.
///
/// ## Syntax
///
/// ```text
/// Event ident carriers? ':' stmt* 'end'
///
/// carriers ::= ('.' '|' params '|')+
/// params   ::= param (',' param)*
/// param    ::= ident ':' type
/// ```
///
/// Carriers are CSP-style data attached to the event — essentially
/// process variables passed in by whichever process invokes the event,
/// providing the context the body needs to run. The same event can be
/// invoked from multiple processes, each supplying its own values for
/// the carriers; the event body is the same code, but its inputs vary
/// per call site. Multiple carriers may appear either chained
/// (`.|x: int|.|y: int|`) or grouped (`.|x: int, y: int|`); both forms
/// are equivalent. Events with no data carrier omit the entire `.|...|`
/// portion.
///
/// ## Naming convention
///
/// Event names are written in `snake_case` and start with a lowercase
/// letter (`handle_irq`, `send_frame`, `reset_buffer`). This separates
/// events visually from process declarations, which by convention start
/// with an uppercase letter (`Notified`, `Handle_eth`, `Reply`).
///
/// ## Scope and visibility
///
/// Three kinds of variable names can appear inside an event body, by
/// where they were declared:
///
/// | Kind    | Declared in                           | Visible in                 | Writable |
/// |---------|---------------------------------------|----------------------------|----------|
/// | Global  | Top-level of the `.fi` file           | Whole file                 | yes      |
/// | Carrier | This event's `.|name: type|` clause   | This event's body          | **no**   |
/// | Local   | Inside the body via `Type name;`      | From decl to end-of-block  | yes      |
///
/// Carriers are read-only inside the event body — they're inputs, not
/// scratch space. If you need to update a value across event invocations,
/// declare it as a global. If you need a mutable scratch local, declare
/// a local and initialise it from the carrier (`int x = carrier;`). Name
/// resolution searches in order: local → carrier → global.
///
/// ## Example
///
/// ```text
/// import "eth.c" as eth;
///
/// int counter;                              // global
///
/// Event handle_irq:                         // no carriers
///     eth.handle_irq(eth);
/// end
///
/// Event handle_packet.|size: int|:          // single carrier
///     int local_buf;                        // local
///     local_buf = eth.alloc(size);          // ok: read carrier, assign to local
///     counter = counter + 1;                // ok: mutate global
///     // size = size - 1;                   // rejected: carriers are read-only
/// end
/// ```
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EventDecl {
    /// Event name (snake_case, lowercase by convention).
    pub name: String,
    /// Carrier parameters in declaration order. Empty for events with
    /// no `.|...|` clause. Each entry is `(type, name)`.
    pub params: Vec<(Type, String)>,
    /// Event body — the sequence of assignments and call statements
    /// between `:` and `end`.
    pub body: Vec<Statement>,
}

/// A *channel event* — an atomic communication action.
///
/// Channel events appear inline inside a process expression and are not
/// declared. They are uniformly two CSP-style I/O atoms — receive
/// (`c?x`) and send (`c!e`) — regardless of whether the channel name
/// `c` refers to an inter-PD channel or to the IRQ pseudo-channel; that
/// distinction is resolved by the validator against the `.fis` file.
///
/// ## Syntax
///
/// ```text
/// chan_event ::= ident '?' ident      // c?x — receive on channel c, bind to x
///              | ident '!' expr       // c!e — send expression e on channel c
/// ```
///
/// ## Examples
///
/// ```text
/// o2d?pkt -> ...        // receive a packet from channel o2d, bind to pkt
/// d2i!pkt -> ...        // forward pkt out on channel d2i
/// irq?159 -> ...        // wait for IRQ 159 (irq is just another channel name here)
/// irq!159 -> ...        // ack IRQ 159
/// ```
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum ChannelEvent {
    /// `c?x` — receive on channel `c`, binding the received value to `x`.
    Recv {
        /// Channel name.
        channel: String,
        /// Local variable receiving the value.
        var: String,
    },
    /// `c!e` — send expression `e` on channel `c`. The `e` field will be
    /// added once the expression grammar lands.
    Send {
        /// Channel name.
        channel: String,
    },
}

/// Parse a single carrier param: `ident ':' type`.
fn carrier_param<'i>(input: &mut &'i str) -> PResult<(Type, String)> {
    let (name, _, ty) = (
        identifier,
        (ws, ':', ws),
        parse_types,
    )
        .parse_next(input)?;
    Ok((ty, name))
}

/// Parse one carrier group: `'.' '|' param (',' param)* '|'`.
fn carrier_group<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    let _ = ('.', ws, '|', ws).parse_next(input)?;
    let params: Vec<(Type, String)> =
        separated(1.., carrier_param, (ws, ',', ws)).parse_next(input)?;
    let _ = (ws, '|').parse_next(input)?;
    Ok(params)
}

/// Parse zero or more chained carrier groups, flattening into one Vec.
fn carriers<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    let groups: Vec<Vec<(Type, String)>> =
        repeat(0.., preceded(ws, carrier_group)).parse_next(input)?;
    Ok(groups.into_iter().flatten().collect())
}

/// Parse an event declaration: `'Event' ident carriers? ':' stmt* 'end'`.
///
/// Full grammar documented on [`EventDecl`].
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<EventDecl> + 'i {
    move |input: &mut &'i str| {
        let _ = (ws, reserved(keyword::EVENT), ws).parse_next(input)?;
        let name = cut_err(identifier)
            .context(StrContext::Label("event name"))
            .parse_next(input)?;
        let params = carriers.parse_next(input)?;
        let _ = cut_err((ws, ':', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral(':')))
            .parse_next(input)?;
        let body: Vec<Statement> =
            repeat(0.., parse_statement(full_input)).parse_next(input)?;
        let _ = cut_err((ws, reserved(keyword::END)))
            .context(StrContext::Expected(StrContextValue::StringLiteral("end")))
            .parse_next(input)?;
        Ok(EventDecl { name, params, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::PrimitiveType;

    #[test]
    fn test_event_no_carrier_single_call() {
        let input = "Event handle_irq: eth.handle_irq(); end";
        let mut remaining = input;
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "handle_irq");
        assert!(evt.params.is_empty());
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
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "send_frame");
        assert_eq!(evt.params.len(), 1);
        assert_eq!(evt.params[0].1, "pkt");
        assert_eq!(evt.params[0].0, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_event_multi_carrier_grouped() {
        let input = "Event two.|x: int, y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.params.len(), 2);
        assert_eq!(evt.params[0].1, "x");
        assert_eq!(evt.params[1].1, "y");
    }

    #[test]
    fn test_event_multi_carrier_chained() {
        let input = "Event two.|x: int|.|y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.params.len(), 2);
        assert_eq!(evt.params[0].1, "x");
        assert_eq!(evt.params[1].1, "y");
    }

    #[test]
    fn test_event_multi_statement_body() {
        let input = "Event handle.|size: int|:
            int local_buf;
            local_buf = eth.alloc();
        end";
        let mut remaining = input;
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 2);
    }

    #[test]
    fn test_event_empty_body() {
        let input = "Event noop: end";
        let mut remaining = input;
        let evt = parse(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "noop");
        assert!(evt.body.is_empty());
    }

    #[test]
    fn test_event_missing_end_fails() {
        let input = "Event foo: eth.go();";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }
}