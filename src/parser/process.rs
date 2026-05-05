//! Parser for Fiducia processes.
//!
//! A *process* is the orchestration layer of a Fiducia protection
//! domain — a CSP-style algebraic expression composed from events,
//! guards, choices, and sequential composition. Following CoreFi
//! paper §4.2:
//!
//! ```text
//! Process ρ ::= Ω                       divergence
//!            | Skip                     successful termination
//!            | evnt → ρ                 event prefixing
//!            | [b: B] ρ                 guarded process
//!            | ρ₁ □ ρ₂                  external choice
//!            | (ρ₁ □ ρ₂) default ρd     default external choice
//!            | ρ₁ ; ρ₂                  sequential composition
//!            | μX. ρ                    recursion (modeled as named
//!                                       sub-processes that recurse by
//!                                       name)
//! ```
//!
//! Processes appear in `.fi` files inside a `Process:` section
//! containing one or more named sub-process declarations:
//!
//! ```text
//! Process:
//!     Notified()      = irq?159 -> Handle_eth(); Notified();
//!     Handle_eth()    = handle_irq -> [rx] Handle_rx() [] [!rx] Skip;
//!                       irq!159 -> Skip;
//!     Reply(pkt: int) = [pass] o2d!pkt -> Skip [] [!pass] handle_ping -> Skip;
//! ```
//!
//! Sub-process names start with an uppercase letter; this both signals
//! intent and lets the parser detect the start of the next declaration
//! while consuming a body. The header is `Name(args)? = body;`, where
//! `args` use the `name: Type` form. Bodies are sequences of process
//! expressions separated and terminated by `;`. Variable declarations
//! cannot appear inside a body — any state needed by guards must be a
//! global declared at the top level of the `.fi` file.
//!
//! ## Operator precedence (loosest → tightest)
//!
//! 1. `;`            — sequential composition (separates body items)
//! 2. `[]`           — external choice / `default`
//! 3. `[guard]`      — guard prefix on a single sub-expression
//! 4. `->`           — event prefix (right-associative)
//! 5. atomic terms   — `Skip`, `Omega`, calls, channel events,
//!    parenthesised groupings, statements
//!
//! ## Limitations
//!
//! Argument lists for sub-process invocations and computation event
//! references are currently restricted to identifiers (and integer
//! literals for IRQ-style channel events). Guard expressions are
//! restricted to `var` or `!var`. These will broaden when the full
//! expression grammar (#105) lands.

use serde::Serialize;
use winnow::combinator::{alt, cut_err, delimited, opt, peek, preceded, separated, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::parser::parse_types;

use super::event::{self, Event};
#[cfg(test)]
use super::event::{CommEvent, CommKind, IrqKind};
use super::expr::LExpr;
use super::lexer::{identifier, keyword, reserved, ws, PResult};
use super::types::Type;

// ============================================================================
// AST
// ============================================================================

/// A named sub-process declaration: `Name(params)? = body;`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessDecl {
    /// Sub-process name (UpperCamelCase by convention).
    pub name: String,
    /// Parameter list. By convention sub-processes carry at most a
    /// single parameter, but the AST allows any number.
    pub params: Vec<(Type, String)>,
    /// Sub-process body — a single process expression. Sequential
    /// composition (`;`) inside the body is captured by [`Process::Seq`].
    pub body: Process,
}

/// A process expression.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum Process {
    /// Successful termination.
    Skip,
    /// Divergence (Ω): infinite-loop terminal.
    Div,
    /// `evnt -> ρ` — event prefix.
    Prefix(Event, Box<Process>),
    /// `ρ₁ ; ρ₂ ; ... ; ρₙ` — sequential composition.
    Seq(Vec<Process>),
    /// `ρ₁ [] ρ₂ [] ... ρₙ` — external choice.
    Choice(Vec<Process>),
    /// `(ρ₁ [] ... [] ρₙ) default ρ_default` — choice with default.
    DefaultChoice {
        /// The guarded branches.
        branches: Vec<Process>,
        /// The branch taken when no guard succeeds.
        default: Box<Process>,
    },
    /// `[guard] ρ` — guarded process.
    Guard(LExpr, Box<Process>),
    /// `Name(args)?` — reference to another sub-process, by name.
    ProcessRef {
        /// Target name.
        name: String,
        /// Argument identifiers (will become `Vec<Expr>` once #105 lands).
        params: Vec<String>,
    },
}

// ============================================================================
// Parsers
// ============================================================================

/// Parse an identifier whose first character is ASCII uppercase. Used
/// for sub-process names and for the body-boundary lookahead.
fn upper_identifier<'i>(input: &mut &'i str) -> PResult<String> {
    identifier
        .verify(|s: &str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .parse_next(input)
}

/// Parse a `name: Type` pair, e.g. `pkt: int` or `rx: bool`.
fn param_pair<'i>(input: &mut &'i str) -> PResult<(Type, String)> {
    let (name, _, _, _, ty) = (identifier, ws, ':', ws, parse_types).parse_next(input)?;
    Ok((ty, name))
}

/// Parse a parameter list `( type ident (',' type ident)* )?`. Empty parens
/// or omitted parens both yield an empty Vec.
fn param_list<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    opt(delimited(
        ('(', ws),
        separated(0.., param_pair, (ws, ',', ws)),
        (ws, ')'),
    ))
    .map(|o| o.unwrap_or_default())
    .parse_next(input)
}

/// Parse a guard expression: `ident` or `'!' ident`.
///
/// Accepts the syntax for validation but produces a unit [`LExpr`]
/// placeholder — variable-name information is discarded until the full
/// logical-expression grammar lands.
fn guard_expr<'i>(input: &mut &'i str) -> PResult<LExpr> {
    alt((
        preceded(('!', ws), identifier).value(LExpr),
        identifier.value(LExpr),
    ))
    .parse_next(input)
}

// ---------------------------------------------------------------------------
// Process expression parsers, top-down by precedence.
//
//     process          → process_choice (';' process_choice)* ';'    (Seq)
//     process_choice   → process_guarded ('[]' process_guarded)*
//                        ('default' process_guarded)?                (Choice / DefaultChoice)
//     process_guarded  → ('[' lexpr ']')? process_atom               (Guard)
//     process_atom     → 'Skip' | 'Omega' | '(' process ')'
//                      | Name '(' args? ')'                          (ProcessRef)
//                      | event '->' process_choice                   (Prefix)
//
// Each layer either dispatches to its own enum variant or delegates
// through to the next-tighter level when the operator isn't present.
// ---------------------------------------------------------------------------

/// Parse a process expression — the body of a sub-process declaration.
/// Top of the precedence chain; handles `;` (sequential composition).
/// Stops at end-of-input or the next sub-process declaration boundary.
fn process<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let mut items: Vec<Process> = Vec::new();
        loop {
            let _ = ws.parse_next(input)?;
            items.push(process_choice(full_input).parse_next(input)?);
            cut_err((ws, ';'))
                .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
                .parse_next(input)?;
            let _ = ws.parse_next(input)?;
            if input.is_empty() || at_subprocess_boundary(input) {
                break;
            }
        }
        Ok(if items.len() == 1 {
            items.into_iter().next().unwrap()
        } else {
            Process::Seq(items)
        })
    }
}

/// Parse a choice expression: `guarded ('[]' guarded)* ('default' guarded)?`.
fn process_choice<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let first = process_guarded(full_input).parse_next(input)?;
        let mut branches = vec![first];
        loop {
            let _ = ws.parse_next(input)?;
            let checkpoint = *input;
            if ('[', ws, ']').parse_next(input).is_ok() {
                branches.push(process_guarded(full_input).parse_next(input)?);
                continue;
            }
            *input = checkpoint;
            break;
        }
        let _ = ws.parse_next(input)?;
        let checkpoint = *input;
        let default = if reserved(keyword::DEFAULT).parse_next(input).is_ok()
            || reserved("default").parse_next(input).is_ok()
        {
            Some(Box::new(process_guarded(full_input).parse_next(input)?))
        } else {
            *input = checkpoint;
            None
        };
        Ok(match (branches.len(), default) {
            (1, None) => branches.into_iter().next().unwrap(),
            (_, None) => Process::Choice(branches),
            (_, Some(d)) => Process::DefaultChoice {
                branches,
                default: d,
            },
        })
    }
}

/// Parse a guarded expression: `('[' guard_expr ']')? atom`.
fn process_guarded<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        let guard = if opt('[').parse_next(input)?.is_some() {
            let _ = ws.parse_next(input)?;
            let g = guard_expr.parse_next(input)?;
            let _ = (ws, ']').parse_next(input)?;
            Some(g)
        } else {
            None
        };
        let inner = process_atom(full_input).parse_next(input)?;
        Ok(match guard {
            Some(g) => Process::Guard(g, Box::new(inner)),
            None => inner,
        })
    }
}

/// Parse an atomic term, with dispatch on syntactic shape:
///
/// - `Skip` / `Omega` — nullary keywords.
/// - `'(' process ')'` — parenthesised group (full process inside).
/// - `Name '(' args? ')'` — sub-process reference (parens mandatory).
/// - `event '->' process_choice` — event prefix; recurses at the
///   choice level (prefix binds tighter than `;` but covers `[]`).
fn process_atom<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        if opt('(').parse_next(input)?.is_some() {
            let inner = process(full_input).parse_next(input)?;
            let _ = (ws, ')').parse_next(input)?;
            return Ok(inner);
        }
        if reserved(keyword::SKIP).parse_next(input).is_ok() {
            return Ok(Process::Skip);
        }
        if reserved("Omega").parse_next(input).is_ok() {
            return Ok(Process::Div);
        }
        let checkpoint = *input;
        if let Ok(p) = process_ref(input) {
            return Ok(p);
        }
        *input = checkpoint;
        let evt = event::parse(input)?;
        let _ = (ws, "->", ws).parse_next(input)?;
        let rest = process_choice(full_input).parse_next(input)?;
        Ok(Process::Prefix(evt, Box::new(rest)))
    }
}

/// Parse a sub-process reference: `Name '(' (ident (',' ident)*)? ')'`.
fn process_ref<'i>(input: &mut &'i str) -> PResult<Process> {
    let name = identifier.parse_next(input)?;
    let params: Vec<String> = delimited(
        (ws, '(', ws),
        separated(0.., identifier, (ws, ',', ws)),
        (ws, ')'),
    )
    .parse_next(input)?;
    Ok(Process::ProcessRef { name, params })
}

/// Look ahead at the start of the next sub-process declaration:
/// `<UpperIdent> (params)? =`. Doesn't consume input.
fn at_subprocess_boundary(input: &mut &str) -> bool {
    peek((ws, upper_identifier, ws, param_list, ws, '='))
        .parse_next(input)
        .is_ok()
}

/// Parse a sub-process declaration: `Name(params)? '=' process ';'`.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProcessDecl> + 'i {
    move |input: &mut &'i str| {
        seq! {
            ProcessDecl {
                _: ws,
                name: upper_identifier,
                _: ws,
                params: param_list,
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                body: process(full_input),
            }
        }
        .parse_next(input)
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_one_subproc(input: &str) -> ProcessDecl {
        let mut remaining = input;
        parse(input)(&mut remaining).unwrap()
    }

    #[test]
    fn test_subprocess_skip_only() {
        let sp = parse_one_subproc("Done() = Skip;");
        assert_eq!(sp.name, "Done");
        assert!(sp.params.is_empty());
        assert!(matches!(sp.body, Process::Skip));
    }

    #[test]
    fn test_subprocess_omega() {
        let sp = parse_one_subproc("Loop() = Omega;");
        assert!(matches!(sp.body, Process::Div));
    }

    #[test]
    fn test_subprocess_with_param() {
        let sp = parse_one_subproc("Reply(pkt: int) = Skip;");
        assert_eq!(sp.params.len(), 1);
        assert_eq!(sp.params[0].1, "pkt");
    }

    #[test]
    fn test_event_prefix_with_call_continuation() {
        let sp = parse_one_subproc("Notified() = irq?159 -> Handle_eth();");
        match &sp.body {
            Process::Prefix(
                Event::IRQEvent {
                    irq,
                    kind: IrqKind::Await,
                },
                rest,
            ) => {
                assert_eq!(*irq, 159);
                match rest.as_ref() {
                    Process::ProcessRef { name, .. } => assert_eq!(name, "Handle_eth"),
                    other => panic!("expected ProcessRef, got {:?}", other),
                }
            }
            other => panic!("expected channel-recv prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_event_send() {
        let sp = parse_one_subproc("Send() = o2d!pkt -> Skip;");
        match &sp.body {
            Process::Prefix(
                Event::CMEvent(CommEvent {
                    channel,
                    kind: CommKind::Send { expr },
                }),
                _,
            ) => {
                assert_eq!(channel, "o2d");
                assert_eq!(expr, "pkt");
            }
            other => panic!("expected channel-send prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_irq_ack() {
        let sp = parse_one_subproc("AckIrq() = irq!42 -> Skip;");
        match &sp.body {
            Process::Prefix(
                Event::IRQEvent {
                    irq,
                    kind: IrqKind::Ack,
                },
                _,
            ) => {
                assert_eq!(*irq, 42);
            }
            other => panic!("expected IRQ ack prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_irq_non_integer_payload_rejected() {
        // `irq` is reserved: payload must be an integer literal.
        let input = "Foo() = irq?bad -> Skip;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_computation_event_prefix() {
        let sp = parse_one_subproc("Foo() = handle_irq -> Skip;");
        match &sp.body {
            Process::Prefix(Event::CPEvent { name, carriers }, _) => {
                assert_eq!(name, "handle_irq");
                assert!(carriers.is_empty());
            }
            other => panic!("expected computation prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_computation_event_prefix_with_carriers() {
        let sp = parse_one_subproc("Foo() = handle_packet.size -> Skip;");
        match &sp.body {
            Process::Prefix(Event::CPEvent { name, carriers }, _) => {
                assert_eq!(name, "handle_packet");
                assert_eq!(carriers, &vec!["size".to_string()]);
            }
            other => panic!("expected computation prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_computation_event_prefix_multi_carriers() {
        let sp = parse_one_subproc("Foo() = handle_two.x.y -> Skip;");
        match &sp.body {
            Process::Prefix(Event::CPEvent { name, carriers }, _) => {
                assert_eq!(name, "handle_two");
                assert_eq!(carriers, &vec!["x".to_string(), "y".to_string()]);
            }
            other => panic!("expected computation prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_choice() {
        let sp = parse_one_subproc("Foo() = [rx] Skip [] [!rx] Omega;");
        match &sp.body {
            Process::Choice(branches) => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_guard() {
        let sp = parse_one_subproc("Foo() = [rx] Skip;");
        match &sp.body {
            Process::Guard(_, _) => {}
            other => panic!("expected Guard, got {:?}", other),
        }
    }

    #[test]
    fn test_subprocess_call_no_args() {
        let sp = parse_one_subproc("Foo() = Notified();");
        match &sp.body {
            Process::ProcessRef { name, params } => {
                assert_eq!(name, "Notified");
                assert!(params.is_empty());
            }
            other => panic!("expected ProcessRef, got {:?}", other),
        }
    }

    #[test]
    fn test_subprocess_call_with_arg() {
        let sp = parse_one_subproc("Foo() = Reply(pkt);");
        match &sp.body {
            Process::ProcessRef { name, params } => {
                assert_eq!(name, "Reply");
                assert_eq!(params, &vec!["pkt".to_string()]);
            }
            other => panic!("expected ProcessRef, got {:?}", other),
        }
    }

    #[test]
    fn test_multi_item_body() {
        let sp = parse_one_subproc("Notified() = irq?159 -> Handle_eth(); Notified();");
        match sp.body {
            Process::Seq(items) => assert_eq!(items.len(), 2),
            other => panic!("expected Seq, got {:?}", other),
        }
    }

    #[test]
    fn test_default_choice() {
        let sp = parse_one_subproc("Foo() = [a] Skip [] [b] Omega default Skip;");
        match &sp.body {
            Process::DefaultChoice { branches, .. } => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected DefaultChoice, got {:?}", other),
        }
    }

    #[test]
    fn test_empty_process_section() {
        let input = "Process:";
        let mut remaining = input;
        let section = parse(input)(&mut remaining);
        assert!(section.is_err());
    }

    #[test]
    fn test_empty_body_rejected() {
        let input = "Foo() = ;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_lowercase_name_rejected() {
        let input = "foo() = Skip;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_statement_in_body_rejected() {
        let input = "Foo() = int rx; Skip;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }
}
