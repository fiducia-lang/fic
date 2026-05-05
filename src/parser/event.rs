//! Parser for Fiducia events.
//!
//! An *event* is the basic building block of a process — an atomic step
//! that participates in the alphabet over which processes are composed.
//! Following the `CoreFi` paper (§4.2), events come in two kinds:
//!
//! - **Computation events** ([`ComputationEvent`]) — *named, declared* blocks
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
use winnow::ascii::digit1;
use winnow::combinator::{alt, cut_err, delimited, opt, preceded, repeat, separated, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::parser::lexer::{identifier, keyword, reserved, ws};
use crate::parser::{parse_statement, parse_types, PResult};

use super::statement::Statement;
use super::types::Type;

/// An event at a use site — what appears on the left of `->` in a
/// process prefix. The two kinds are unified here because at parse time
/// the prefix LHS is generic over both forms; whether we're looking at
/// a channel atom or a reference to a declared computation event is a
/// choice the parser makes locally.
///
/// Note that [`CPEvent`] carries only a *reference* (name + args) to a
/// declared computation event; the full declaration ([`ComputationEvent`])
/// lives in an `Events:` section and is resolved at validation time.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum Event {
    /// Reference to a declared computation event: `name(args)?`.
    CPEvent {
        /// Name of the referenced computation event.
        name: String,
        /// Argument identifiers passed at the use site (will become
        /// `Vec<Expr>` once the expression grammar lands).
        args: Vec<String>,
    },
    /// Inline channel I/O atom: `c?x` (receive) or `c!e` (send).
    CMEvent(ChannelEvent),
}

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
/// | Carrier | This event's `.|name: type|` clause   | Process parameter          | **no**   |
/// | Local   | Inside the body via `Type name;`      | From decl to end-of-block  | yes      |
///
/// Carriers are from parameterised processes. They are read-only inside the event body — they're inputs, not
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
pub struct ComputationEvent {
    /// Event name (`snake_case`, lowercase by convention).
    pub name: String,
    /// Carrier parameters in declaration order. Empty for events with
    /// no `.|...|` clause. Each entry is `(type, name)`.
    pub params: Vec<(Type, String)>,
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

/// Parse a computation event declaration: `Event ident carriers? ':' stmt* 'end'`.
///
/// Full grammar documented on [`ComputationEvent`]. Use this when the
/// caller's context is the `Events:` section, where only declarations
/// can appear.
pub fn parse_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ComputationEvent> + 'i {
    move |input: &mut &'i str| {
        seq! {
            ComputationEvent {
                _: (ws, reserved(keyword::EVENT), ws),
                name: cut_err(identifier).context(StrContext::Label("event name")),
                params: carriers,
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

/// Parse a computation-event reference: `ident ('(' ident (',' ident)* ')')?`.
/// Returns the name and argument list (no types — just identifiers, until the
/// expression grammar lands). The same shape is used by sub-process calls in
/// process bodies; disambiguation is the caller's responsibility (typically
/// by checking for a following `->`).
pub fn comp_event_ref<'i>(input: &mut &'i str) -> PResult<(String, Vec<String>)> {
    let name = identifier.parse_next(input)?;
    let args: Vec<String> = opt(delimited(
        ('(', ws),
        separated(0.., identifier, (ws, ',', ws)),
        (ws, ')'),
    ))
    .map(Option::unwrap_or_default)
    .parse_next(input)?;
    Ok((name, args))
}

/// Unified event parser — the LHS of a process prefix `event -> ρ`.
///
/// Tries the channel-event form (`c?x` / `c!e`) first; on failure falls
/// back to a computation-event reference (`name(args)?`). Use this when
/// the caller has committed to "the next thing is an event" but doesn't
/// know which kind it is. When the kind *is* known up front (e.g. an
/// `Events:` section can only hold declarations), prefer [`chan_event`],
/// [`comp_event_ref`], or [`parse_decl`] directly.
pub fn parse<'i>(input: &mut &'i str) -> PResult<Event> {
    alt((
        chan_event.map(Event::CMEvent),
        comp_event_ref.map(|(name, args)| Event::CPEvent { name, args }),
    ))
    .parse_next(input)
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
///
/// ## Deviation from traditional CSP — no selective receive
///
/// Traditional CSP (and CSP# / FDR) supports *selective receive*, where
/// the right-hand side of `?` may be a value pattern: `c?3` means "wait
/// only for the message `3`; ignore everything else". `CoreFi`
/// deliberately does **not** support this form. Reasons:
///
/// 1. **Deadlock-freedom.** A selective receive blocks until the
///    matching value arrives. If no sender ever produces it, the
///    process is stuck. `CoreFi`'s well-typedness story (paper §4.1
///    Wf1 — channel engagement) aims to *eliminate* deadlock by
///    construction; selective receive opens a fresh source of it.
/// 2. **Grammar simplicity.** The RHS of `?` is always an identifier
///    (variable to bind), never a value pattern. The validator and
///    type system don't have to distinguish the two cases.
/// 3. **Model-checker cost.** Each selective receive becomes a
///    state-transition condition; with N possible payload values the
///    LTS branches multiply. Bind-then-guard keeps transitions value-
///    insensitive at the channel boundary.
///
/// The same expressiveness is recovered by binding then guarding:
///
/// ```text
/// // CSP / CSP# — rejected
/// c?ACK -> handle_ack -> Skip [ ] c?NACK -> handle_nack -> Skip
///
/// // CoreFi — bind, then dispatch via guards (when expression
/// // grammar lands, #105)
/// c?msg -> [msg == ACK] handle_ack -> Skip
///       [ ] [msg == NACK] handle_nack -> Skip
/// ```
///
/// The verbosity cost is one extra step; the verification benefit is
/// large — every receive becomes "any message unblocks", and message
/// content selection lives in guards where it can be analysed
/// directly.
///
/// ## Send payload — no `CExpr` (call expressions)
///
/// On the `c!e` side, `e` is restricted to value-producing,
/// side-effect-free expressions: literals, variable references,
/// arithmetic expressions ([`AExpr`](super::expr::AExpr)), and
/// logical expressions ([`LExpr`](super::expr::LExpr)). Call
/// expressions ([`CExpr`](super::expr::CExpr)) are deliberately
/// **rejected** as the payload of a send. Reasons:
///
/// 1. **Atomicity of channel events.** A send is one CSP event,
///    observable as a single transition in the LTS. Embedding a call
///    inside it would entangle the call's side effects (memory writes,
///    external I/O) with the communication step; the model checker
///    would have to reason about both as one atom, and the alphabet
///    stops being purely communication.
/// 2. **Boundary preservation.** "External calls happen only inside
///    computation events" is the invariant that gives `CoreFi` a clean
///    separation between observable communication and internal
///    computation. `c!CExpr` violates that — it is an observable event
///    that secretly runs side-effecting code. The CSP# state-space
///    argument we made for read-only carriers has the same shape: keep
///    observable atoms value-typed, not call-typed.
///
/// The user-visible cost is one extra step — the call moves into a
/// computation event:
///
/// ```text
/// // Rejected: anonymous external call inside a send
/// // c!eth.get_packet()
///
/// // Accepted: bind in a computation event, then send
/// Event get_pkt: pkt = eth.get_packet(); end
/// Process p: get_pkt -> c!pkt -> ...
/// ```
///
/// In return every `c!e` reduces to *evaluate `e`, then send* with no
/// opaque effects, and the LTS stays clean. This decision is taken for
/// simplicity now and may be revisited as the model and tooling
/// mature.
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
    /// added once the expression grammar lands. The validator will check
    /// that `e`'s type matches the declared channel payload type.
    Send {
        /// Channel name.
        channel: String,
    },
}

/// Parse an inline channel event: `ident '?' (ident | int)` for receive
/// or `ident '!' (ident | int)` for send. Integer literals are accepted
/// on both sides as a stopgap for IRQ-style atoms (`irq?159`, `irq!159`)
/// and other primitive payloads, and will broaden to full expressions
/// when the expression grammar lands. The send payload is parsed for
/// validation but currently discarded — `ChannelEvent::Send` doesn't
/// carry it yet.
pub fn chan_event<'i>(input: &mut &'i str) -> PResult<ChannelEvent> {
    let channel = identifier.parse_next(input)?;
    let _ = ws.parse_next(input)?;
    if opt('?').parse_next(input)?.is_some() {
        let _ = ws.parse_next(input)?;
        let var: String =
            alt((identifier, digit1.map(|s: &str| s.to_string()))).parse_next(input)?;
        return Ok(ChannelEvent::Recv { channel, var });
    }
    let _ = '!'.parse_next(input)?;
    let _ = ws.parse_next(input)?;
    let _value: String =
        alt((identifier, digit1.map(|s: &str| s.to_string()))).parse_next(input)?;
    Ok(ChannelEvent::Send { channel })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::types::PrimitiveType;

    #[test]
    fn test_event_no_carrier_single_call() {
        let input = "Event handle_irq: eth.handle_irq(); end";
        let mut remaining = input;
        let evt = parse_decl(input)(&mut remaining).unwrap();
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
        let evt = parse_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "send_frame");
        assert_eq!(evt.params.len(), 1);
        assert_eq!(evt.params[0].1, "pkt");
        assert_eq!(evt.params[0].0, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_event_multi_carrier_grouped() {
        let input = "Event two.|x: int, y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.params.len(), 2);
        assert_eq!(evt.params[0].1, "x");
        assert_eq!(evt.params[1].1, "y");
    }

    #[test]
    fn test_event_multi_carrier_chained() {
        let input = "Event two.|x: int|.|y: int|: eth.go(); end";
        let mut remaining = input;
        let evt = parse_decl(input)(&mut remaining).unwrap();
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
        let evt = parse_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.body.len(), 2);
    }

    #[test]
    fn test_event_empty_body() {
        let input = "Event noop: end";
        let mut remaining = input;
        let evt = parse_decl(input)(&mut remaining).unwrap();
        assert_eq!(evt.name, "noop");
        assert!(evt.body.is_empty());
    }

    #[test]
    fn test_event_missing_end_fails() {
        let input = "Event foo: eth.go();";
        let mut remaining = input;
        assert!(parse_decl(input)(&mut remaining).is_err());
    }
}
