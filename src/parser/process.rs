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
//!     Notified():           irq?159 -> Handle_eth(); Notified() end
//!     Handle_eth():         bool rx = eth.has_rx();
//!                           handle_irq -> [rx] Handle_rx() [ ] [!rx] Skip;
//!                           irq!159 -> Skip
//!                           end
//!     Reply(pkt):           bool pass = eth.isforward(pkt);
//!                           [pass] o2d!pkt -> Skip [ ] [!pass] handle_ping -> Skip
//!                           end
//! ```
//!
//! Each sub-process body is terminated by `end`, mirroring the
//! convention used for `Event` declarations.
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
use winnow::Parser;
use winnow::ascii::digit1;
use winnow::combinator::{alt, cut_err, opt, preceded, repeat, separated, terminated};
use winnow::error::{StrContext, StrContextValue};

use crate::parser::lexer::{identifier, keyword, reserved, ws, PResult};
use crate::parser::{parse_statement, parse_types};

use super::event::ChannelEvent;
use super::statement::Statement;
use super::types::Type;

// ============================================================================
// AST
// ============================================================================

/// A `Process:` section — a collection of named sub-process declarations.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessSection {
    /// The sub-processes declared in this section, in source order.
    pub subprocesses: Vec<SubProcessDecl>,
}

/// A named sub-process declaration: `Name(params): body end`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SubProcessDecl {
    /// Sub-process name (UpperCamelCase by convention).
    pub name: String,
    /// Optional parameter list. By convention sub-processes carry at
    /// most a single parameter, but the AST allows any number.
    pub params: Vec<(Type, String)>,
    /// Sub-process body, a sequence of process expressions.
    pub body: Vec<ProcessExpr>,
}

/// A process expression — the recursive structure of a process body.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum ProcessExpr {
    /// Successful termination.
    Skip,
    /// Divergence (Ω): infinite-loop terminal.
    Omega,
    /// `evnt -> ρ` — event prefix.
    Prefix(EventRef, Box<ProcessExpr>),
    /// `ρ₁ [] ρ₂ [] ... ρₙ` — external choice across N branches.
    Choice(Vec<ProcessExpr>),
    /// `(ρ₁ [] ... [] ρₙ) default ρ_default` — choice with default.
    DefaultChoice {
        /// The guarded branches.
        branches: Vec<ProcessExpr>,
        /// The branch taken when no guard succeeds.
        default: Box<ProcessExpr>,
    },
    /// `[guard] ρ` — guarded process.
    Guard(GuardExpr, Box<ProcessExpr>),
    /// `Name(args)` — sub-process invocation. Whether the name resolves
    /// to a sub-process or a computation event is decided by validation.
    Call {
        /// Target name.
        name: String,
        /// Argument identifiers (will become `Vec<Expr>` once #105 lands).
        args: Vec<String>,
    },
    /// An inline statement (e.g. `bool rx = eth.has_rx();`).
    Stmt(Statement),
}

/// What can appear on the left of `->` in a process expression.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum EventRef {
    /// A channel I/O atom: `c?x` or `c!e`.
    Channel(ChannelEvent),
    /// A reference to a declared computation event: `event_name(args)`.
    Computation {
        /// Event name.
        name: String,
        /// Carrier argument identifiers (will become `Vec<Expr>` later).
        args: Vec<String>,
    },
}

/// A guard expression — currently restricted to `var` or `!var` until
/// the full expression grammar lands.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum GuardExpr {
    /// `[x]` — true when the variable `x` is truthy.
    Var(String),
    /// `[!x]` — true when the variable `x` is falsy.
    Not(String),
}

// ============================================================================
// Parsers
// ============================================================================

/// Parse an arg list `( ident (',' ident)* )?`, returning identifier names.
fn arg_list<'i>(input: &mut &'i str) -> PResult<Vec<String>> {
    let opened = opt(('(', ws)).parse_next(input)?;
    if opened.is_none() {
        return Ok(Vec::new());
    }
    let args: Vec<String> =
        separated(0.., identifier, (ws, ',', ws)).parse_next(input)?;
    let _ = (ws, ')').parse_next(input)?;
    Ok(args)
}

/// Parse a parameter list `( type ident (',' type ident)* )?`. Empty parens
/// or omitted parens both yield an empty Vec.
fn param_list<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    let opened = opt(('(', ws)).parse_next(input)?;
    if opened.is_none() {
        return Ok(Vec::new());
    }
    // Empty `()` is allowed.
    if opt(')').parse_next(input)?.is_some() {
        return Ok(Vec::new());
    }
    let one = |input: &mut &'i str| -> PResult<(Type, String)> {
        let ty = parse_types.parse_next(input)?;
        let _ = ws.parse_next(input)?;
        let name = identifier.parse_next(input)?;
        Ok((ty, name))
    };
    let params: Vec<(Type, String)> =
        separated(1.., one, (ws, ',', ws)).parse_next(input)?;
    let _ = (ws, ')').parse_next(input)?;
    Ok(params)
}

/// Parse a channel event: `ident '?' ident_or_int` or `ident '!' ident_or_int`.
fn chan_event<'i>(input: &mut &'i str) -> PResult<ChannelEvent> {
    let channel = identifier.parse_next(input)?;
    let _ = ws.parse_next(input)?;
    let recv = opt('?').parse_next(input)?;
    if recv.is_some() {
        let _ = ws.parse_next(input)?;
        // RHS of receive is either an identifier (var to bind) or an int literal.
        let var: String = alt((
            identifier,
            digit1.map(|s: &str| s.to_string()),
        ))
        .parse_next(input)?;
        return Ok(ChannelEvent::Recv { channel, var });
    }
    let _ = '!'.parse_next(input)?;
    let _ = ws.parse_next(input)?;
    // RHS of send is currently restricted to identifier or int literal until
    // the expression grammar lands; the value field is dropped for now since
    // ChannelEvent::Send doesn't carry it yet.
    let _value: String = alt((
        identifier,
        digit1.map(|s: &str| s.to_string()),
    ))
    .parse_next(input)?;
    Ok(ChannelEvent::Send { channel })
}

/// Parse a guard expression: `ident` or `'!' ident`.
fn guard_expr<'i>(input: &mut &'i str) -> PResult<GuardExpr> {
    let neg = opt('!').parse_next(input)?;
    let _ = ws.parse_next(input)?;
    let name = identifier.parse_next(input)?;
    Ok(if neg.is_some() {
        GuardExpr::Not(name)
    } else {
        GuardExpr::Var(name)
    })
}

/// Parse a `Name(args)?` reference — used for both sub-process calls
/// (when used as a `term`) and computation event references (when on
/// the LHS of `->`).
fn name_with_args<'i>(input: &mut &'i str) -> PResult<(String, Vec<String>)> {
    let name = identifier.parse_next(input)?;
    let args = arg_list.parse_next(input)?;
    Ok((name, args))
}

/// Parse an atomic term: Skip, Omega, parenthesised expression, statement,
/// channel event, or call/name reference.
fn term<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProcessExpr> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        // Parenthesised group
        if opt('(').parse_next(input)?.is_some() {
            let inner = process_expr(full_input).parse_next(input)?;
            let _ = (ws, ')').parse_next(input)?;
            return Ok(inner);
        }
        // Skip / Omega keywords
        if reserved(keyword::SKIP).parse_next(input).is_ok() {
            return Ok(ProcessExpr::Skip);
        }
        if reserved("Omega").parse_next(input).is_ok() {
            return Ok(ProcessExpr::Omega);
        }
        // Statement: try first since it commits via cut_err on `=` or type
        // keyword. parse_statement consumes the trailing `;`.
        let checkpoint = *input;
        if let Ok(stmt) = parse_statement(full_input).parse_next(input) {
            return Ok(ProcessExpr::Stmt(stmt));
        }
        *input = checkpoint;
        // Channel event vs call: lookahead for '?' or '!' between identifier
        // and operator. Both consume identifier first.
        let checkpoint = *input;
        if let Ok(cev) = chan_event.parse_next(input) {
            return Ok(ProcessExpr::Prefix(
                EventRef::Channel(cev),
                Box::new(parse_after_arrow(full_input, input)?),
            ));
        }
        *input = checkpoint;
        // Otherwise: parse name(args), then check for '->' to disambiguate
        // computation event vs sub-process call.
        let (name, args) = name_with_args.parse_next(input)?;
        let _ = ws.parse_next(input)?;
        if opt(("->")).parse_next(input)?.is_some() {
            let rest = process_expr(full_input).parse_next(input)?;
            return Ok(ProcessExpr::Prefix(
                EventRef::Computation { name, args },
                Box::new(rest),
            ));
        }
        Ok(ProcessExpr::Call { name, args })
    }
}

/// Parse the RHS of `->` (a process expression) after `->` has been consumed.
fn parse_after_arrow<'i>(full_input: &'i str, input: &mut &'i str) -> PResult<ProcessExpr> {
    let _ = (ws, "->", ws).parse_next(input)?;
    process_expr(full_input).parse_next(input)
}

/// Parse a guarded expression: `('[' guard_expr ']')? prefix`.
fn guarded<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProcessExpr> + 'i {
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
        let inner = term(full_input).parse_next(input)?;
        Ok(match guard {
            Some(g) => ProcessExpr::Guard(g, Box::new(inner)),
            None => inner,
        })
    }
}

/// Parse a choice expression: `guarded ('[]' guarded)* ('default' guarded)?`.
fn choice<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProcessExpr> + 'i {
    move |input: &mut &'i str| {
        let first = guarded(full_input).parse_next(input)?;
        let mut branches = vec![first];
        loop {
            let _ = ws.parse_next(input)?;
            let checkpoint = *input;
            // Try `[]` (with optional internal whitespace).
            if ('[', ws, ']').parse_next(input).is_ok() {
                let next = guarded(full_input).parse_next(input)?;
                branches.push(next);
                continue;
            }
            *input = checkpoint;
            break;
        }
        // Optional default clause.
        let _ = ws.parse_next(input)?;
        let checkpoint = *input;
        let default = if reserved(keyword::OTHERWISE).parse_next(input).is_ok()
            || reserved("default").parse_next(input).is_ok()
        {
            let dflt = guarded(full_input).parse_next(input)?;
            Some(Box::new(dflt))
        } else {
            *input = checkpoint;
            None
        };
        Ok(match (branches.len(), default) {
            (1, None) => branches.into_iter().next().unwrap(),
            (_, None) => ProcessExpr::Choice(branches),
            (_, Some(d)) => ProcessExpr::DefaultChoice {
                branches,
                default: d,
            },
        })
    }
}

/// Parse a single process expression (no leading `;`).
fn process_expr<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ProcessExpr> + 'i {
    move |input: &mut &'i str| choice(full_input).parse_next(input)
}

/// Parse a process body — a sequence of process expressions separated /
/// terminated by `;`, ending at the `end` keyword.
fn process_body<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<Vec<ProcessExpr>> + 'i {
    move |input: &mut &'i str| {
        let mut items: Vec<ProcessExpr> = Vec::new();
        loop {
            let _ = ws.parse_next(input)?;
            // Stop at `end`.
            let checkpoint = *input;
            if reserved(keyword::END).parse_next(input).is_ok() {
                *input = checkpoint;
                break;
            }
            *input = checkpoint;
            // Parse one item: either a statement (already includes `;`) or
            // a process expression (with optional trailing `;`).
            let expr = process_expr(full_input).parse_next(input)?;
            // For non-Stmt items, a trailing `;` is permitted as separator
            // or terminator. Stmt items already consumed their `;`.
            if !matches!(expr, ProcessExpr::Stmt(_)) {
                let _ = ws.parse_next(input)?;
                let _ = opt(';').parse_next(input)?;
            }
            items.push(expr);
        }
        Ok(items)
    }
}

/// Parse a sub-process declaration: `Name(params)? ':' body 'end'`.
pub fn subprocess_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<SubProcessDecl> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        let name = identifier.parse_next(input)?;
        let _ = ws.parse_next(input)?;
        let params = param_list.parse_next(input)?;
        let _ = cut_err((ws, ':', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral(':')))
            .parse_next(input)?;
        let body = process_body(full_input).parse_next(input)?;
        let _ = cut_err((ws, reserved(keyword::END)))
            .context(StrContext::Expected(StrContextValue::StringLiteral("end")))
            .parse_next(input)?;
        Ok(SubProcessDecl { name, params, body })
    }
}

/// Parse a `Process:` section: `'Process' ':' subprocess_decl*`.
pub fn parse<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ProcessSection> + 'i {
    move |input: &mut &'i str| {
        let _ = (ws, reserved(keyword::PROCESS), ws, ':', ws).parse_next(input)?;
        let subprocesses: Vec<SubProcessDecl> =
            repeat(0.., preceded(ws, subprocess_decl(full_input))).parse_next(input)?;
        Ok(ProcessSection { subprocesses })
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_one_subproc(input: &str) -> SubProcessDecl {
        let mut remaining = input;
        subprocess_decl(input)(&mut remaining).unwrap()
    }

    #[test]
    fn test_subprocess_skip_only() {
        let sp = parse_one_subproc("Done(): Skip end");
        assert_eq!(sp.name, "Done");
        assert!(sp.params.is_empty());
        assert_eq!(sp.body.len(), 1);
        assert!(matches!(sp.body[0], ProcessExpr::Skip));
    }

    #[test]
    fn test_subprocess_omega() {
        let sp = parse_one_subproc("Loop(): Omega end");
        assert!(matches!(sp.body[0], ProcessExpr::Omega));
    }

    #[test]
    fn test_subprocess_with_param() {
        let sp = parse_one_subproc("Reply(int pkt): Skip end");
        assert_eq!(sp.params.len(), 1);
        assert_eq!(sp.params[0].1, "pkt");
    }

    #[test]
    fn test_event_prefix_with_call_continuation() {
        let sp = parse_one_subproc("Notified(): irq?159 -> Handle_eth() end");
        assert_eq!(sp.body.len(), 1);
        match &sp.body[0] {
            ProcessExpr::Prefix(EventRef::Channel(ChannelEvent::Recv { channel, var }), rest) => {
                assert_eq!(channel, "irq");
                assert_eq!(var, "159");
                match rest.as_ref() {
                    ProcessExpr::Call { name, .. } => assert_eq!(name, "Handle_eth"),
                    other => panic!("expected Call, got {:?}", other),
                }
            }
            other => panic!("expected channel-recv prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_event_send() {
        let sp = parse_one_subproc("Send(): o2d!pkt -> Skip end");
        match &sp.body[0] {
            ProcessExpr::Prefix(EventRef::Channel(ChannelEvent::Send { channel }), _) => {
                assert_eq!(channel, "o2d");
            }
            other => panic!("expected channel-send prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_computation_event_prefix() {
        let sp = parse_one_subproc("Foo(): handle_irq -> Skip end");
        match &sp.body[0] {
            ProcessExpr::Prefix(EventRef::Computation { name, args }, _) => {
                assert_eq!(name, "handle_irq");
                assert!(args.is_empty());
            }
            other => panic!("expected computation prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_choice() {
        let sp = parse_one_subproc("Foo(): [rx] Skip [ ] [!rx] Omega end");
        match &sp.body[0] {
            ProcessExpr::Choice(branches) => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_guard() {
        let sp = parse_one_subproc("Foo(): [rx] Skip end");
        match &sp.body[0] {
            ProcessExpr::Guard(GuardExpr::Var(v), _) => assert_eq!(v, "rx"),
            other => panic!("expected Guard, got {:?}", other),
        }
    }

    #[test]
    fn test_subprocess_call_no_args() {
        let sp = parse_one_subproc("Foo(): Notified() end");
        match &sp.body[0] {
            ProcessExpr::Call { name, args } => {
                assert_eq!(name, "Notified");
                assert!(args.is_empty());
            }
            other => panic!("expected Call, got {:?}", other),
        }
    }

    #[test]
    fn test_subprocess_call_with_arg() {
        let sp = parse_one_subproc("Foo(): Reply(pkt) end");
        match &sp.body[0] {
            ProcessExpr::Call { name, args } => {
                assert_eq!(name, "Reply");
                assert_eq!(args, &vec!["pkt".to_string()]);
            }
            other => panic!("expected Call, got {:?}", other),
        }
    }

    #[test]
    fn test_multi_item_body() {
        let sp = parse_one_subproc("Notified(): irq?159 -> Handle_eth(); Notified() end");
        assert_eq!(sp.body.len(), 2);
    }

    #[test]
    fn test_inline_statement_in_body() {
        // Initialiser-bearing declarations (`bool rx = eth.has_rx();`) need
        // the full expression grammar (#105). For now we test the
        // currently-parseable case: a bare typed declaration.
        let sp = parse_one_subproc(
            "Handle_eth():
                int rx;
                handle_irq -> Skip
            end",
        );
        assert_eq!(sp.body.len(), 2);
        assert!(matches!(sp.body[0], ProcessExpr::Stmt(_)));
    }

    #[test]
    fn test_default_choice() {
        let sp = parse_one_subproc("Foo(): [a] Skip [ ] [b] Omega default Skip end");
        match &sp.body[0] {
            ProcessExpr::DefaultChoice { branches, .. } => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected DefaultChoice, got {:?}", other),
        }
    }

    #[test]
    fn test_process_section_two_subprocs() {
        let input = "Process:
            Notified(): irq?159 -> Handle_eth() end
            Handle_eth(): handle_irq -> Skip end
        ";
        let mut remaining = input;
        let section = parse(input)(&mut remaining).unwrap();
        assert_eq!(section.subprocesses.len(), 2);
        assert_eq!(section.subprocesses[0].name, "Notified");
        assert_eq!(section.subprocesses[1].name, "Handle_eth");
    }

    #[test]
    fn test_empty_process_section() {
        let input = "Process:";
        let mut remaining = input;
        let section = parse(input)(&mut remaining).unwrap();
        assert!(section.subprocesses.is_empty());
    }
}
