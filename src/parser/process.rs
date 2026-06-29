//! Parser for Fiducia processes.
//!
//! A *process* is the orchestration layer of a Fiducia protection
//! domain — a CSP-style algebraic expression composed from events,
//! guards, choices, and sequential composition. Following `CoreFi`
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
//! Processes appear in `.fi` files as flat declarations with the `proc`
//! keyword:
//!
//! ```text
//! proc Notified()      { irq?159 -> Handle_eth(); Notified(); }
//! proc Handle_eth()    { handle_irq -> Dispatch(); }
//! proc Dispatch()      { [rx] receive -> Skip [] [!rx] cleanup -> Skip; }
//! proc Reply(pkt: int) { [pass] o2d!pkt -> Skip [] [!pass] handle_ping -> Skip; }
//! ```
//!
//! Every process referenced (`Handle_eth`, `Dispatch`) is declared in
//! the same file; `receive`, `cleanup`, `handle_irq`, `handle_ping`
//! are computation events declared as `evt` declarations, and `irq`,
//! `o2d` are channel names from the surrounding `.fis`.
//!
//! Process names use `UpperCamelCase`. The header is
//! `proc Name(args)? { body }`, where `args` use the `name: Type` form.
//! Bodies are enclosed in `{}` and contain variable declarations (`x: Type;`)
//! interleaved with process expressions, separated by `;`. Variable declarations
//! self-terminate with `;`; process expressions use `;` as the body-item
//! separator. Assignment statements and external calls belong in `evt` declarations.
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
//! literals for IRQ-style channel events).

use serde::Serialize;
use std::ops::Range;

use winnow::combinator::{
    alt, cut_err, delimited, eof, fail, not, opt, peek, preceded, separated, seq, terminated,
};
use winnow::error::{ErrMode, StrContext, StrContextValue};
use winnow::stream::Stream;
use winnow::Parser;

use crate::parser::typed_param;

use super::event::{self, Event};
#[cfg(test)]
use super::event::{CommEvent, CommKind, IrqKind};
use super::expr::{parse as parse_expr, Expr};
use super::lexer::{identifier, keyword, reserved, symbol, ws, PResult};
use super::statement::{var_decl, VarDecl};
use super::types::Type;

// ============================================================================
// AST
// ============================================================================

/// One `platform.entry` pair from a process's `@bind(...)` annotation.
///
/// Maps the process to a platform's kernel entry point (e.g.
/// `microkit.notified`). `fic` only *records* these — resolving them to a
/// concrete entry point, and rejecting unknown or conflicting targets, is the
/// project layer's job (`fire`) and lands with the binding work (#190).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BindAnnotation {
    /// Platform namespace (e.g. `microkit`, `cheri`).
    pub platform: String,
    /// Entry point name within the platform (e.g. `notified`).
    pub entry: String,
    /// Byte span of the `platform.entry` pair in the source.
    pub span: Range<usize>,
}

/// A named process declaration: `@bind(...)?  proc Name(params) { body }`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ProcessDecl {
    /// Process name (`UpperCamelCase` by convention).
    pub name: String,
    /// Parameter list. By convention processes carry at most a
    /// single parameter, but the AST allows any number.
    pub params: Vec<(Type, String)>,
    /// Process body — a single process expression. Sequential
    /// composition (`;`) inside the body is captured by [`Process::Seq`].
    pub body: Process,
    /// Platform entry-point bindings from a single `@bind(...)` annotation
    /// (empty if absent). A process with no binding is *internal* — not
    /// directly callable by the kernel. `fic` records these only; resolving
    /// them is deferred to the project layer (`fire`, #190).
    pub binds: Vec<BindAnnotation>,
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
    Guard(Expr, Box<Process>),
    /// `Name(args)?` — reference to another process, by name.
    ProcessRef {
        /// Target name.
        name: String,
        /// Argument identifiers (will become `Vec<Expr>` once #105 lands).
        params: Vec<String>,
    },
    /// A local variable declaration inside a process body: `ident ':' Type ';'`.
    /// Assignments and external calls are not permitted in process bodies —
    /// side effects belong exclusively in `evt` declarations.
    Decl(VarDecl),
}

// ============================================================================
// Parsers
// ============================================================================

/// Parse one `platform.entry` pair inside an `@bind(...)` group.
fn bind_pair<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<BindAnnotation> + 'i {
    move |input: &mut &'i str| {
        // Leading whitespace is consumed by the `@bind(` prefix / `,` separator
        // in `bind_group`, so `start` already points at the pair itself.
        let start = full_input.len() - input.len();
        let mut ann = seq! {
            BindAnnotation {
                platform: identifier.map(str::to_string)
                    .context(StrContext::Label("platform name")),
                _: '.',
                entry: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("entry point name")),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        ann.span = start..(full_input.len() - input.len());
        Ok(ann)
    }
}

/// Parse a `@bind(p1.e1, p2.e2, ...)` annotation: one or more
/// `platform.entry` pairs in a single group. `fic` records the pairs;
/// resolving them to kernel entry points is the project layer's job (`fire`).
fn bind_group<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<Vec<BindAnnotation>> + 'i {
    move |input: &mut &'i str| {
        preceded(
            (ws, "@bind", ws),
            // Commit once the `@bind` keyword is seen.
            cut_err(delimited(
                ('(', ws),
                separated(1.., bind_pair(full_input), (ws, ',', ws)),
                (ws, ')'),
            ))
            .context(StrContext::Expected(StrContextValue::Description(
                "@bind(platform.entry, ...), e.g. @bind(microkit.notified)",
            ))),
        )
        .parse_next(input)
    }
}

/// Parse a process declaration: `@bind(...)?  'proc' Name(params) '{' body '}'`.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProcessDecl> + 'i {
    move |input: &mut &'i str| {
        let binds: Vec<BindAnnotation> = opt(bind_group(full_input))
            .parse_next(input)?
            .unwrap_or_default();
        if !binds.is_empty() {
            // The annotation only attaches to a process declaration — commit.
            cut_err(peek((ws, reserved(keyword::PROC))))
                .context(StrContext::Expected(StrContextValue::Description(
                    "`proc` declaration after the @bind annotation",
                )))
                .parse_next(input)?;
        }
        let mut decl = seq! {
            ProcessDecl {
                _: (ws, reserved(keyword::PROC), ws),
                name: cut_err(process_name)
                    .context(StrContext::Label("process name")),
                _: ws,
                params: param_list,
                _: cut_err((ws, '{', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('{'))),
                body: process_body(full_input),
                _: cut_err((ws, '}'))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
                binds: "".value(Vec::new()),
            }
        }
        .parse_next(input)?;
        decl.binds = binds;
        Ok(decl)
    }
}

/// Parse the `{...}` body of a process declaration.
///
/// A body item is either a [`VarDecl`] (self-terminated with `;`) or a
/// process expression (uses `;` as the item separator). The two forms may
/// be freely interspersed. The body must contain at least one item.
///
/// Only variable declarations are permitted as statements — assignments and
/// external calls belong in `evt` declarations.
fn process_body<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let mut items: Vec<Process> = Vec::new();
        loop {
            ws.parse_next(input)?;
            if at_process_boundary(input).is_ok() {
                break;
            }
            // Save position: var_decl may partially consume before failing.
            let checkpoint = input.checkpoint();
            match var_decl(full_input).parse_next(input) {
                Ok(decl) => {
                    // VarDecl self-terminates with ';' — no external separator needed.
                    items.push(Process::Decl(decl));
                }
                Err(ErrMode::Backtrack(_)) => {
                    // Restore to checkpoint — parse a process expression instead.
                    input.reset(&checkpoint);
                    let expr = choices(full_input)(input)?;
                    items.push(expr);
                    ws.parse_next(input)?;
                    if at_process_boundary(input).is_ok() {
                        break;
                    }
                    // More items follow: require the ';' separator.
                    cut_err(';')
                        .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
                        .parse_next(input)?;
                }
                Err(e) => return Err(e),
            }
        }
        let has_proc_expr = items.iter().any(|i| !matches!(i, Process::Decl(_)));
        if items.is_empty() || !has_proc_expr {
            return cut_err(fail)
                .context(StrContext::Label(
                    "process body must contain at least one process expression",
                ))
                .parse_next(input);
        }
        Ok(if items.len() == 1 {
            items.into_iter().next().unwrap()
        } else {
            Process::Seq(items)
        })
    }
}

/// Parse an identifier whose first character is ASCII uppercase. Used
/// for process names and for the body-boundary lookahead.
fn upper_identifier<'i>(input: &mut &'i str) -> PResult<String> {
    identifier
        .verify(|s: &&str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .map(str::to_string)
        .parse_next(input)
}

/// Parse a process name in declaration position: an `UpperCamelCase`
/// identifier.
fn process_name<'i>(input: &mut &'i str) -> PResult<String> {
    identifier
        .verify(|s: &str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .map(str::to_string)
        .parse_next(input)
}

/// Parse a parameter list `( ident ':' Type (',' ident ':' Type)* )?`.
/// Empty parens or omitted parens both yield an empty Vec.
fn param_list<'i>(input: &mut &'i str) -> PResult<Vec<(Type, String)>> {
    opt(delimited(
        ('(', ws),
        separated(0.., typed_param, (ws, ',', ws)),
        (ws, ')'),
    ))
    .map(Option::unwrap_or_default)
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
//     process_guarded  → ('[' expr ']')? process_prefix              (Guard)
//     process_prefix   → event '->' process_prefix                   (Prefix, right-associative)
//                      | process_atom                                (fall through)
//     process_atom     → 'Skip' | 'Div' | '(' process ')'
//                      | Name '(' args? ')'                          (ProcessRef)
//
// Each layer either dispatches to its own enum variant or falls through
// to the next-tighter layer when the operator isn't present. The choice-
// branch restriction (Hoare 1985 §1.1.3, pages 7–10) is enforced via
// `is_valid_choice_branch` — see that function's doc for the per-shape
// rules and what is deferred to validation.
// ---------------------------------------------------------------------------

/// Parse a process expression — the body of a process declaration.
/// Top of the precedence chain; handles `;` (sequential composition).
///
/// Items are separated by `;` (no trailing `;`). The smart separator
/// only consumes `;` when another item follows; if the next thing is
/// a declaration terminator (end-of-input, `)`, or the next process
/// declaration), the `;` stays for the outer parser to consume.
fn process<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        let sep = terminated(
            (ws, reserved(symbol::SEQUENTIAL), ws),
            not(alt((preceded(ws, eof).value(()), at_process_boundary))),
        );
        let items: Vec<Process> = separated(1.., choices(full_input), sep).parse_next(input)?;
        Ok(if items.len() == 1 {
            items.into_iter().next().unwrap()
        } else {
            Process::Seq(items)
        })
    }
}

/// Peek-only stop signal for the `process` loop. Succeeds without
/// consuming input when the `;`-separated body is about to end:
///
/// - A closing paren `)` — we're inside a parenthesised group.
/// - A closing brace `}` — we're at the end of a `proc { }` body.
fn at_process_boundary<'i>(input: &mut &'i str) -> PResult<()> {
    alt((peek((ws, ')')).value(()), peek((ws, '}')).value(()))).parse_next(input)
}

/// Parse a choice expression: `guarded ('[]' guarded)* ('default' guarded)?`.
///
/// When the choice has more than one branch (or a `default`), each
/// branch must carry a discriminator. The parser checks this
/// structurally — see [`is_valid_choice_branch`] — recursing into
/// compounds (`Seq`'s first element, nested `Choice`'s already-
/// validated branches). The only deferred case is `ProcessRef`,
/// which the validator must resolve against the symbol table.
fn choices<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    type Parts = (Vec<Process>, Option<Box<Process>>);
    move |input: &mut &'i str| {
        cut_err(
            (
                separated(1.., guard(full_input), (ws, '[', ws, ']')),
                opt(preceded(
                    (ws, reserved(keyword::DEFAULT)),
                    guard(full_input).map(Box::new),
                )),
            )
                .verify(|(b, d): &Parts| choice_branches_valid(b, d.is_some())),
        )
        .context(StrContext::Label(
            "choice branches must be guarded, prefix-led, or a process reference",
        ))
        .map(|(branches, default): Parts| {
            if branches.len() == 1 && default.is_none() {
                branches.into_iter().next().unwrap()
            } else {
                Process::Choice { branches, default }
            }
        })
        .parse_next(input)
    }
}

/// True iff the parsed branches are admissible as a choice. The
/// default arm is *not* checked — it's taken when no other branch's
/// guard succeeds, so being the fallback already discriminates it
/// without needing its own prefix/guard/ref.
///
/// Returns true unconditionally when there's only one branch and no
/// default — that's not really a choice, just a guarded/prefixed/
/// atomic process.
fn choice_branches_valid(branches: &[Process], has_default: bool) -> bool {
    let is_choice = branches.len() > 1 || has_default;
    !is_choice || branches.iter().all(is_valid_choice_branch)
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
#[allow(clippy::match_same_arms)] // Per-shape arms documented above; merging
                                  // them would obscure the case analysis.
fn is_valid_choice_branch(p: &Process) -> bool {
    match p {
        Process::Skip | Process::Div | Process::Decl(_) => false,
        Process::Prefix(_, _) | Process::Guard(_, _) | Process::ProcessRef { .. } => true,
        Process::Seq(items) => items.first().is_some_and(is_valid_choice_branch),
        Process::Choice { .. } => true,
    }
}

/// Is `e` structurally capable of being boolean-valued?
///
/// Guards must evaluate to `bool` (`CoreFi`'s `[b : B]`). The final
/// authority is the type checker (#107/#117) — a bare `[flag]` needs the
/// type environment, and a call's return type needs #116 — but an `Expr`
/// whose **top node** is arithmetic/bitwise (`a + b`, `x << 2`), an
/// integer literal, or `sizeof` can never be boolean, so those are
/// rejected at parse time with a precise span. Arithmetic *inside* a
/// comparison (`[a + b == c]`) is of course fine — only the top node is
/// judged here.
fn is_boolean_shaped(e: &Expr) -> bool {
    use super::expr::{BinaryOp, Lit, UnaryOp};
    match e {
        Expr::Lit(Lit::Bool(_)) | Expr::Var(_) | Expr::Call(_) | Expr::Field { .. } => true,
        Expr::Lit(_) | Expr::Sizeof(_) => false,
        Expr::Unary { op, .. } => matches!(op, UnaryOp::Not),
        Expr::Binary { op, .. } => matches!(
            op,
            BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or
        ),
    }
}

/// Parse a guarded process: `('[' expr ']')? prefix`.
fn guard<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        alt((
            seq!(Process::Guard(
                delimited(
                    (ws, '[', ws),
                    cut_err(
                        parse_expr(full_input)
                            .verify(is_boolean_shaped)
                            .context(StrContext::Label("guard"))
                            .context(StrContext::Expected(StrContextValue::Description(
                                "a boolean-valued expression (comparison, &&, ||, !, \
                                 boolean variable or call) — arithmetic like `a + b` \
                                 is not a guard",
                            ))),
                    ),
                    (ws, ']')
                ),
                prefixed(full_input).map(Box::new),
            )),
            prefixed(full_input),
        ))
        .parse_next(input)
    }
}

/// Parse a prefix expression: `event '->' prefix` (right-associative)
/// or fall through to an atom. Atoms are tried first — `Skip`, `Div`,
/// parens, and `Name(args)` are unambiguous and don't take an event
/// prefix. Leading whitespace is consumed once here for both branches.
fn prefixed<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        preceded(
            ws,
            alt((
                atom(full_input),
                seq!(Process::Prefix(
                    event::parse(full_input),
                    _: (ws, "->", ws),
                    prefixed(full_input).map(Box::new),
                )),
            )),
        )
        .parse_next(input)
    }
}

/// Parse an atomic process: `Skip`, `Div`, parens, or `Name(args)`.
/// Caller is responsible for leading whitespace.
fn atom<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Process> + 'i {
    move |input: &mut &'i str| {
        alt((
            delimited(('(', ws), process(full_input), (ws, ')')),
            reserved(keyword::SKIP).value(Process::Skip),
            reserved(keyword::DIV).value(Process::Div),
            ref_proc,
        ))
        .parse_next(input)
    }
}

/// Parse a process reference: `UIdent '(' (ident (',' ident)*)? ')'`.
/// The name must begin with an ASCII uppercase letter — this distinguishes
/// process references from computation-event names at parse time.
fn ref_proc<'i>(input: &mut &'i str) -> PResult<Process> {
    seq! { Process::ProcessRef {
        name: upper_identifier,
        params: delimited(
            (ws, '(', ws),
            separated(0.., identifier.map(str::to_string), (ws, ',', ws)),
            (ws, ')'),
        ),
    }}
    .parse_next(input)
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
        let sp = parse_one_process("proc Done() { Skip; }");
        assert_eq!(sp.name, "Done");
        assert!(sp.params.is_empty());
        assert!(matches!(sp.body, Process::Skip));
    }

    #[test]
    fn test_process_init_must_be_uppercase() {
        // The boot process is `UpperCamelCase` like any other; lowercase
        // `init` is not a process name.
        let sp = parse_one_process("proc Init() { notify_peer!1 -> Skip; }");
        assert_eq!(sp.name, "Init");
        assert!(sp.params.is_empty());

        let input = "proc init() { notify_peer!1 -> Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_process_lowercase_name_rejected() {
        let input = "proc handler() { Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_bind_annotation_single() {
        let sp = parse_one_process("@bind(microkit.notified)\nproc Notified() { Skip; }");
        assert_eq!(sp.name, "Notified");
        assert_eq!(sp.binds.len(), 1);
        assert_eq!(sp.binds[0].platform, "microkit");
        assert_eq!(sp.binds[0].entry, "notified");
    }

    #[test]
    fn test_bind_group_multiple_platforms() {
        // One @bind(...) groups several platform.entry pairs on a single line.
        let src = "@bind(microkit.notified, cheri.interrupt_handler)\nproc Notified() { Skip; }";
        let sp = parse_one_process(src);
        assert_eq!(sp.binds.len(), 2);
        assert_eq!(sp.binds[0].platform, "microkit");
        assert_eq!(sp.binds[0].entry, "notified");
        assert_eq!(sp.binds[1].platform, "cheri");
        assert_eq!(sp.binds[1].entry, "interrupt_handler");
    }

    #[test]
    fn test_stacked_bind_lines_rejected() {
        // Bindings must be one group; stacking multiple @bind lines is rejected.
        let input = "@bind(microkit.notified)\n@bind(cheri.interrupt_handler)\nproc N() { Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_bind_pair_span_bounds() {
        // Each pair's span covers just the `platform.entry` text.
        let src = "@bind(microkit.notified)\nproc Notified() { Skip; }";
        let sp = parse_one_process(src);
        let span = sp.binds[0].span.clone();
        assert_eq!(&src[span], "microkit.notified");
    }

    #[test]
    fn test_bind_on_init_allowed() {
        // Explicit bind on the boot process coexists with the name convention.
        let sp = parse_one_process("@bind(cheri.init)\nproc Init() { Skip; }");
        assert_eq!(sp.name, "Init");
        assert_eq!(sp.binds[0].entry, "init");
    }

    #[test]
    fn test_unannotated_process_has_no_binds() {
        let sp = parse_one_process("proc Done() { Skip; }");
        assert!(sp.binds.is_empty());
    }

    #[test]
    fn test_bind_missing_dot_rejected() {
        let input = "@bind(microkit notified)\nproc Notified() { Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_bind_without_proc_rejected() {
        let input = "@bind(microkit.notified)\nevt handle: eth.go();";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_process_div() {
        let sp = parse_one_process("proc Loop() { Div; }");
        assert!(matches!(sp.body, Process::Div));
    }

    #[test]
    fn test_process_with_param() {
        let sp = parse_one_process("proc Reply(pkt: int) { Skip; }");
        assert_eq!(sp.params.len(), 1);
        assert_eq!(sp.params[0].1, "pkt");
    }

    #[test]
    fn test_event_prefix_with_call_continuation() {
        let sp = parse_one_process("proc Notified() { irq?159 -> Handle_eth(); }");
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
        let sp = parse_one_process("proc Send() { o2d!pkt -> Skip; }");
        match &sp.body {
            Process::Prefix(
                Event::CMEvent(CommEvent {
                    channel,
                    kind: CommKind::Send { expr },
                }),
                _,
            ) => {
                assert_eq!(channel, "o2d");
                assert_eq!(expr, &Expr::Var("pkt".to_string()));
            }
            other => panic!("expected channel-send prefix, got {:?}", other),
        }
    }

    #[test]
    fn test_irq_ack() {
        let sp = parse_one_process("proc AckIrq() { irq!42 -> Skip; }");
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
        let input = "proc Foo() { irq?bad -> Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_computation_event_prefix() {
        let sp = parse_one_process("proc Foo() { handle_irq -> Skip; }");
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
        let sp = parse_one_process("proc Foo() { handle_packet.size -> Skip; }");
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
        let sp = parse_one_process("proc Foo() { handle_two.x.y -> Skip; }");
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
        let sp = parse_one_process("proc Foo() { [rx] e1 -> Skip [] [!rx] e2 -> Div; }");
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
        // Bare `Skip` / `Div` aren't admissible branches.
        let input = "proc Foo() { Skip [] Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_choice_guarded_atom_branches_allowed() {
        let sp = parse_one_process("proc Foo() { [a] Skip [] [b] Div; }");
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
        let sp = parse_one_process("proc Foo() { Bar() [] Baz(); }");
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
        let sp = parse_one_process("proc Foo() { (Bar(); Skip) [] Qux(); }");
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
        let input = "proc Foo() { (Skip; Bar()) [] Qux(); }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_guard_rejects_arithmetic_top_node() {
        // [a + b] can never be boolean — rejected at parse time.
        for bad in [
            "proc F() { [a + b] Skip; }",
            "proc F() { [42] Skip; }",
            "proc F() { [x << 2] Skip; }",
            "proc F() { [sizeof(uint8)] Skip; }",
            "proc F() { [-x] Skip; }",
        ] {
            let mut remaining = bad;
            assert!(parse(bad)(&mut remaining).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn test_guard_accepts_boolean_shapes() {
        // Arithmetic inside a comparison is fine; bare vars and calls are
        // presumed boolean until the type checker (#107) judges them.
        for ok in [
            "proc F() { [a + b == c] Skip; }",
            "proc F() { [eir % 2 == 1] Skip; }",
            "proc F() { [(eir & (1 << 25)) != 0] Skip; }",
            "proc F() { [!flag && ready] Skip; }",
            "proc F() { [eth.isforward()] Skip; }",
            "proc F() { [true] Skip; }",
        ] {
            let mut remaining = ok;
            assert!(parse(ok)(&mut remaining).is_ok(), "should accept {ok}");
        }
    }

    #[test]
    fn test_guard() {
        let sp = parse_one_process("proc Foo() { [rx] Skip; }");
        match &sp.body {
            Process::Guard(_, _) => {}
            other => panic!("expected Guard, got {:?}", other),
        }
    }

    #[test]
    fn test_process_ref_no_args() {
        let sp = parse_one_process("proc Foo() { Notified(); }");
        match &sp.body {
            Process::ProcessRef { name, params } => {
                assert_eq!(name, "Notified");
                assert!(params.is_empty());
            }
            other => panic!("expected ProcessRef, got {:?}", other),
        }
    }

    #[test]
    fn test_process_ref_lowercase_rejected() {
        // Lowercase names are computation events, not process references.
        let input = "proc Foo() { notified(); }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_process_ref_with_arg() {
        let sp = parse_one_process("proc Foo() { Reply(pkt); }");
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
        let sp = parse_one_process("proc Notified() { irq?159 -> Handle_eth(); Notified(); }");
        match sp.body {
            Process::Seq(items) => assert_eq!(items.len(), 2),
            other => panic!("expected Seq, got {:?}", other),
        }
    }

    #[test]
    fn test_default_choice() {
        let sp = parse_one_process("proc Foo() { [a] e1 -> Skip [] [b] e2 -> Div default Skip; }");
        match &sp.body {
            Process::Choice {
                branches,
                default: Some(d),
            } => {
                assert_eq!(branches.len(), 2);
                assert!(matches!(**d, Process::Skip));
            }
            other => panic!("expected Choice with default, got {:?}", other),
        }
    }

    #[test]
    fn test_decl_in_body() {
        // Variable declaration followed by a process expression.
        let sp = parse_one_process("proc Foo() { buf: int; handle_irq -> Skip; }");
        match sp.body {
            Process::Seq(items) => {
                assert_eq!(items.len(), 2);
                assert!(matches!(items[0], Process::Decl(_)));
                assert!(matches!(items[1], Process::Prefix(_, _)));
            }
            other => panic!("expected Seq, got {:?}", other),
        }
    }

    #[test]
    fn test_decl_only_body_rejected() {
        // A body of only variable declarations is rejected (no process expression).
        let input = "proc Foo() { x: int; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_call_stmt_in_body_rejected() {
        // Function calls are not allowed directly in a proc body.
        let input = "proc Foo() { eth.go(); }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_missing_proc_keyword_rejected() {
        let input = "Foo() = Skip;";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_empty_body_rejected() {
        let input = "proc Foo() { }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_lowercase_name_rejected() {
        let input = "proc foo() { Skip; }";
        let mut remaining = input;
        assert!(parse(input)(&mut remaining).is_err());
    }
}
