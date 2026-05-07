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
//!                                       processes that recurse by
//!                                       name)
//! ```
//!
//! Processes appear in `.fi` files inside a `Process:` section
//! containing one or more named process declarations:
//!
//! ```text
//! Process:
//!     Notified()      = irq?159 -> Handle_eth(); Notified();
//!     Handle_eth()    = handle_irq -> Dispatch();
//!     Dispatch()      = [rx] receive -> Skip [] [!rx] cleanup -> Skip;
//!     Reply(pkt: int) = [pass] o2d!pkt -> Skip [] [!pass] handle_ping -> Skip;
//! ```
//!
//! Every process referenced (`Handle_eth`, `Dispatch`) is declared in
//! the same section; `receive`, `cleanup`, `handle_irq`, `handle_ping`
//! are computation events declared in the file's `Events:` section,
//! and `irq`, `o2d` are channel names from the surrounding `.fis`.
//!
//! Process names start with an uppercase letter; this both signals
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
//! 2. `[]` / `default` — external choice; each branch must carry a
//!    discriminator. The parser checks structurally and recurses
//!    into `Seq`'s first item and nested `Choice`. The only deferred
//!    case is `ProcessRef`, where the validator must resolve the
//!    name. See [`is_valid_choice_branch`].
//! 3. `[b]`          — guard
//! 4. `->`           — event prefix (right-associative; Hoare page 4)
//! 5. atoms          — `Skip`, `Div`, parens, process reference `Name(args)?`
//!
//! Concrete consequences:
//!
//! - `e -> P [] e2 -> Q` ≡ `Choice([Prefix(e, P), Prefix(e2, Q)])` —
//!   the prefix binds tighter than the choice, so each branch is its
//!   own prefix.
//! - `e -> P ; Q` ≡ `(e -> P) ; Q` — prefix tighter than `;`.
//! - `[b] e -> P [] e2 -> Q` ≡
//!   `Choice([Guard(b, Prefix(e, P)), Prefix(e2, Q)])` — guard binds
//!   the first branch only. Outer-guarding the whole choice requires
//!   explicit parens: `[b] (e -> P [] e2 -> Q)`.
//! - `p1 ; p2 [] p3` ≡ `p1 ; (p2 [] p3)` — `;` is loosest.
//!
//! Parenthesisation cuts through: `( ... )` re-enters at the top of
//! the precedence chain (`process`).
//!
//! ## Limitations
//!
//! Argument lists for process invocations and computation event
//! references are currently restricted to identifiers (and integer
//! literals for IRQ-style channel events). Guard expressions are
//! restricted to `var` or `!var`. These will broaden when the full
//! expression grammar (#105) lands.

use serde::Serialize;
use winnow::combinator::{alt, cut_err, delimited, opt, peek, preceded, separated, seq};
use winnow::error::{AddContext, StrContext, StrContextValue};
use winnow::stream::Stream;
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

/// A named process declaration: `Name(params)? = body;`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessDecl {
    /// Process name (UpperCamelCase by convention).
    pub name: String,
    /// Parameter list. By convention processes carry at most a
    /// single parameter, but the AST allows any number.
    pub params: Vec<(Type, String)>,
    /// Process body — a single process expression. Sequential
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
    /// `ρ₁ [] ρ₂ [] ... ρₙ` — external choice, with an optional
    /// `default` arm taken when no branch's guard succeeds.
    Choice {
        /// The guarded branches.
        branches: Vec<Process>,
        /// The fallback when no branch's guard succeeds. `None` means
        /// the choice has no default arm.
        default: Option<Box<Process>>,
    },
    /// `[guard] ρ` — guarded process.
    Guard(LExpr, Box<Process>),
    /// `Name(args)?` — reference to another process, by name.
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

/// Parse a process declaration: `Name(params)? '=' process ';'`.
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

/// Parse an identifier whose first character is ASCII uppercase. Used
/// for process names and for the body-boundary lookahead.
fn upper_identifier<'i>(input: &mut &'i str) -> PResult<String> {
    identifier
        .verify(|s: &str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .parse_next(input)
}

/// Parse a `name: Type` pair, e.g. `pkt: int` or `rx: bool`.
fn param_pair<'i>(input: &mut &'i str) -> PResult<(Type, String)> {
    let (name, _, ty) = (identifier, (ws, ':', ws), parse_types).parse_next(input)?;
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
// Loosest → tightest:
//
//     process          → process_choice (';' process_choice)* ';'    (Seq)
//     process_choice   → process_guarded ('[]' process_guarded)*
//                        ('default' process_guarded)?                (Choice with optional default;
//                                                                     all branches must be prefix-led)
//     process_guarded  → ('[' lexpr ']')? process_prefix             (Guard)
//     process_prefix   → event '->' process_prefix                   (Prefix, right-associative)
//                      | process_atom                                (fall through)
//     process_atom     → 'Skip' | 'Div' | '(' process ')'
//                      | Name '(' args? ')'                          (ProcessRef)
//
// Each layer either dispatches to its own enum variant or falls through
// to the next-tighter layer when the operator isn't present. The choice
// branch restriction (Hoare 1985 §1.1.3, pages 7–10) is enforced after
// parsing: if the choice has more than one branch, every branch must be
// `Prefix(...)` or `Guard(_, Prefix(...))`.
// ---------------------------------------------------------------------------

/// Parse a process expression — the body of a process declaration.
/// Top of the precedence chain; handles `;` (sequential composition).
/// Stops at end-of-input or the next process declaration boundary.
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
            if input.is_empty() || at_process_boundary(input) {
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
///
/// When the choice has more than one branch (or a `default`), each
/// branch must carry a discriminator. The parser checks this
/// structurally — see [`is_valid_choice_branch`] — recursing into
/// compounds (`Seq`'s first element, nested `Choice`'s already-
/// validated branches). The only deferred case is `ProcessRef`,
/// which the validator must resolve against the symbol table.
fn process_choice<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        // Parse: one-or-more branches separated by `[]`, optional `default`.
        let (branches, default): (Vec<Process>, Option<Box<Process>>) = (
            separated(1.., process_guarded(full_input), (ws, '[', ws, ']')),
            opt(preceded(
                (ws, reserved(keyword::DEFAULT)),
                process_guarded(full_input).map(Box::new),
            )),
        )
            .parse_next(input)?;
        // Validate: when this is genuinely a choice (≥2 branches or
        // has a default), every branch must carry a discriminator.
        if !choice_branches_valid(&branches, default.as_deref()) {
            return Err(cut_invalid_choice_branch(input));
        }
        // Build: collapse the single-branch-no-default case to its
        // inner shape; otherwise wrap.
        Ok(match (branches.len(), default) {
            (1, None) => branches.into_iter().next().unwrap(),
            (_, default) => Process::Choice { branches, default },
        })
    }
}

/// True iff the parsed branches and optional default are admissible
/// as a choice. Returns true unconditionally when there's only one
/// branch and no default — that's not really a choice, just a
/// guarded/prefixed/atomic process.
fn choice_branches_valid(branches: &[Process], default: Option<&Process>) -> bool {
    let is_choice = branches.len() > 1 || default.is_some();
    if !is_choice {
        return true;
    }
    branches.iter().all(is_valid_choice_branch) && default.is_none_or(is_valid_choice_branch)
}

/// Construct a `Cut` error for an invalid choice — branches that
/// can't reduce to a discriminator. `Cut` (rather than `Backtrack`)
/// because we're committed: we've already parsed the `[]` separator.
fn cut_invalid_choice_branch(
    input: &mut &str,
) -> winnow::error::ErrMode<winnow::error::ContextError> {
    winnow::error::ErrMode::Cut(winnow::error::ContextError::new().add_context(
        input,
        &input.checkpoint(),
        StrContext::Label("choice branches must be guarded, prefix-led, or a process reference"),
    ))
}

/// Parse a guarded expression: `('[' guard_expr ']')? prefix`.
fn process_guarded<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        alt((
            seq!(Process::Guard(
                delimited((ws, '[', ws), guard_expr, (ws, ']')),
                process_prefix(full_input).map(Box::new),
            )),
            process_prefix(full_input),
        ))
        .parse_next(input)
    }
}

/// Parse a prefix expression: `event '->' prefix` (right-associative)
/// or fall through to an atom. Atoms are tried first — `Skip`, `Div`,
/// parens, and `Name(args)` are unambiguous and don't take an event
/// prefix.
fn process_prefix<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        alt((
            process_atom(full_input),
            seq!(Process::Prefix(
                event::parse,
                _: (ws, "->", ws),
                process_prefix(full_input).map(Box::new),
            )),
        ))
        .parse_next(input)
    }
}

/// Parse an atomic process: `Skip`, `Div`, parens, or `Name(args)`.
fn process_atom<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let _ = ws.parse_next(input)?;
        alt((
            delimited(('(', ws), process(full_input), (ws, ')')),
            reserved(keyword::SKIP).value(Process::Skip),
            reserved(keyword::DIV).value(Process::Div),
            process_ref,
        ))
        .parse_next(input)
    }
}

/// Parse a process reference: `Name '(' (ident (',' ident)*)? ')'`.
fn process_ref<'i>(input: &mut &'i str) -> PResult<Process> {
    seq! { Process::ProcessRef {
        name: identifier,
        params: delimited(
            (ws, '(', ws),
            separated(0.., identifier, (ws, ',', ws)),
            (ws, ')'),
        ),
    }}
    .parse_next(input)
}

/// Returns true iff `p` is admissible as a branch of an external
/// choice at *parse time*. The function recurses into compound shapes
/// instead of deferring them to validation, so most reducibility
/// checks are done structurally:
///
/// - `Prefix` / `Guard` — immediate discriminators (event or boolean).
/// - `Skip` / `Div` — rejected: always-enabled, no possible
///   reduction.
/// - `Seq(items)` — admissible iff `items[0]` is admissible. Only the
///   first element determines the branch's first event; later items
///   can be anything.
/// - `Choice { .. }` — always admissible. Each inner branch was
///   already validated when the nested choice was parsed, so the
///   compound inherits validity.
/// - `ProcessRef` — admitted at parse, *deferred* to name resolution.
///   The parser doesn't yet have the symbol table; the validator
///   must reject references that resolve to bare `Skip` / `Div`.
///
/// Compounds reach the choice via parens (`(P; Q) [] R`), because
/// `;` is looser than `[]` at the top level.
fn is_valid_choice_branch(p: &Process) -> bool {
    match p {
        Process::Skip | Process::Div => false,
        Process::Prefix(_, _) | Process::Guard(_, _) | Process::ProcessRef { .. } => true,
        Process::Seq(items) => items.first().is_some_and(is_valid_choice_branch),
        Process::Choice { .. } => true,
    }
}

/// Look ahead at a stop signal for the `process` loop. Two cases
/// terminate the `;`-separated body:
///
/// - The next thing is the start of another process declaration:
///   `<UpperIdent> (params)? =`.
/// - The next thing is a closing paren `)`, which means we're inside
///   a parenthesised group and the outer `process_atom` is about to
///   consume it.
///
/// Doesn't consume input.
fn at_process_boundary(input: &mut &str) -> bool {
    if peek((ws, ')')).parse_next(input).is_ok() {
        return true;
    }
    peek((ws, upper_identifier, ws, param_list, ws, '='))
        .parse_next(input)
        .is_ok()
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_one_process(input: &str) -> ProcessDecl {
        let mut remaining = input;
        parse(input)(&mut remaining).unwrap()
    }

    #[test]
    fn test_process_skip_only() {
        let sp = parse_one_process("Done() = Skip;");
        assert_eq!(sp.name, "Done");
        assert!(sp.params.is_empty());
        assert!(matches!(sp.body, Process::Skip));
    }

    #[test]
    fn test_process_omega() {
        let sp = parse_one_process("Loop() = Div;");
        assert!(matches!(sp.body, Process::Div));
    }

    #[test]
    fn test_process_with_param() {
        let sp = parse_one_process("Reply(pkt: int) = Skip;");
        assert_eq!(sp.params.len(), 1);
        assert_eq!(sp.params[0].1, "pkt");
    }

    #[test]
    fn test_event_prefix_with_call_continuation() {
        let sp = parse_one_process("Notified() = irq?159 -> Handle_eth();");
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
        let sp = parse_one_process("Send() = o2d!pkt -> Skip;");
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
        let sp = parse_one_process("AckIrq() = irq!42 -> Skip;");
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
        let sp = parse_one_process("Foo() = handle_irq -> Skip;");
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
        let sp = parse_one_process("Foo() = handle_packet.size -> Skip;");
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
        let sp = parse_one_process("Foo() = handle_two.x.y -> Skip;");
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
        // Branches must be prefix-led; each one is a guarded prefix here.
        let sp = parse_one_process("Foo() = [rx] e1 -> Skip [] [!rx] e2 -> Div;");
        match &sp.body {
            Process::Choice {
                branches,
                default: None,
            } => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_choice_unguarded_skip_rejected() {
        // Bare `Skip` / `Div` aren't admissible branches — there's
        // nothing to discriminate them.
        let input = "Foo() = Skip [] Skip;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_choice_guarded_atom_branches_allowed() {
        // Each branch is guarded; the boolean resolves the choice, so
        // bare atoms are fine inside the guard.
        let sp = parse_one_process("Foo() = [a] Skip [] [b] Div;");
        match &sp.body {
            Process::Choice {
                branches,
                default: None,
            } => assert_eq!(branches.len(), 2),
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_choice_processref_branches_allowed() {
        // Process references are admitted at parse time; whether a
        // reference resolves to a bare `Skip` / `Div` is a name-
        // resolution / validation concern.
        let sp = parse_one_process("Foo() = Bar() [] Baz();");
        match &sp.body {
            Process::Choice {
                branches,
                default: None,
            } => assert_eq!(branches.len(), 2),
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_choice_seq_branch_via_parens() {
        // Compound shapes (Seq) reach the choice via parens — `;` is
        // looser than `[]` at the top level. The Seq's first item is
        // a ProcessRef so it's deferred to validation; later items
        // (here a Skip) don't matter because they don't drive the
        // branch's first event.
        let sp = parse_one_process("Foo() = (Bar(); Skip;) [] Qux();");
        match &sp.body {
            Process::Choice {
                branches,
                default: None,
            } => {
                assert_eq!(branches.len(), 2);
                assert!(matches!(branches[0], Process::Seq(_)));
                assert!(matches!(branches[1], Process::ProcessRef { .. }));
            }
            other => panic!("expected Choice, got {:?}", other),
        }
    }

    #[test]
    fn test_choice_seq_branch_with_skip_first_rejected() {
        // The Seq starts with `Skip`, so its first event would be
        // "successful termination" — no discriminator. Caught by
        // structural recursion at parse time, no name resolution
        // needed.
        let input = "Foo() = (Skip; Bar();) [] Qux();";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_guard() {
        let sp = parse_one_process("Foo() = [rx] Skip;");
        match &sp.body {
            Process::Guard(_, _) => {}
            other => panic!("expected Guard, got {:?}", other),
        }
    }

    #[test]
    fn test_process_ref_no_args() {
        let sp = parse_one_process("Foo() = Notified();");
        match &sp.body {
            Process::ProcessRef { name, params } => {
                assert_eq!(name, "Notified");
                assert!(params.is_empty());
            }
            other => panic!("expected ProcessRef, got {:?}", other),
        }
    }

    #[test]
    fn test_process_ref_with_arg() {
        let sp = parse_one_process("Foo() = Reply(pkt);");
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
        let sp = parse_one_process("Notified() = irq?159 -> Handle_eth(); Notified();");
        match sp.body {
            Process::Seq(items) => assert_eq!(items.len(), 2),
            other => panic!("expected Seq, got {:?}", other),
        }
    }

    #[test]
    fn test_default_choice() {
        // All branches and the default must be prefix-led.
        let sp = parse_one_process("Foo() = [a] e1 -> Skip [] [b] e2 -> Div default e3 -> Skip;");
        match &sp.body {
            Process::Choice {
                branches,
                default: Some(_),
            } => {
                assert_eq!(branches.len(), 2);
            }
            other => panic!("expected Choice with default, got {:?}", other),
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
