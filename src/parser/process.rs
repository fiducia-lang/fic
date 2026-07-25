//! Parser for Fiducia processes.
//!
//! Processes appear in `.fi` files as flat declarations with the `proc`
//! keyword. See [`crate::ast::process`] for the AST node documentation.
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

use winnow::combinator::{
    alt, cut_err, delimited, eof, fail, not, opt, peek, preceded, repeat, separated, seq,
    terminated,
};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::ast::{BindAnnotation, Event, Expr, ExprKind, Process, ProcessDecl, Type};
use crate::parser::typed_param;

use super::event;
use super::expr::parse as parse_expr;
use super::lexer::{
    guard_depth, identifier, keyword, reserved, symbol, upper_identifier, ws, Input, PResult,
};
use super::statement::var_decl;

// ============================================================================
// Parsers
// ============================================================================

/// Parse one `platform.entry` pair inside an `@bind(...)` group.
///
/// Leading whitespace is consumed by the `@bind(` prefix / `,` separator in
/// `bind_group`, so the span here already starts at the pair itself.
fn bind_pair(input: &mut Input<'_>) -> PResult<BindAnnotation> {
    let (mut ann, span) = seq! {
        BindAnnotation {
            platform: identifier.map(str::to_string)
                .context(StrContext::Label("platform name")),
            _: '.',
            entry: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("entry point name")),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    ann.span = span;
    Ok(ann)
}

/// Parse a `@bind(p1.e1, p2.e2, ...)` annotation: one or more
/// `platform.entry` pairs in a single group. `fic` records the pairs;
/// resolving them to kernel entry points is the project layer's job (`fire`).
fn bind_group(input: &mut Input<'_>) -> PResult<Vec<BindAnnotation>> {
    preceded(
        (ws, "@bind", ws),
        // Commit once the `@bind` keyword is seen.
        cut_err(delimited(
            ('(', ws),
            separated(1.., bind_pair, (ws, ',', ws)),
            (ws, ')'),
        ))
        .context(StrContext::Expected(StrContextValue::Description(
            "@bind(platform.entry, ...), e.g. @bind(microkit.notified)",
        ))),
    )
    .parse_next(input)
}

/// Parse a process declaration: `@bind(...)?  'proc' Name(params) '{' body '}'`.
pub fn parse(input: &mut Input<'_>) -> PResult<ProcessDecl> {
    let binds: Vec<BindAnnotation> = opt(bind_group).parse_next(input)?.unwrap_or_default();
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
            name: cut_err(upper_identifier)
                .context(StrContext::Label("process name")),
            _: ws,
            params: param_list,
            _: cut_err((ws, '{', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral('{'))),
            body: process_body,
            _: cut_err((ws, '}'))
                .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
            binds: "".value(Vec::new()),
        }
    }
    .parse_next(input)?;
    decl.binds = binds;
    Ok(decl)
}

/// Parse one item of a process body: a [`VarDecl`] (self-terminated with
/// `;`) or a process expression, which needs an explicit `;` separator
/// unless it's the body's last item.
///
/// `choices` commits hard (`cut_err`) as soon as it starts matching, so it
/// must never be attempted while sitting at the closing boundary (`)` or
/// `}`) — the `not(at_process_boundary)` guard keeps that branch from ever
/// firing there, leaving `alt` to backtrack cleanly out of the whole item
/// instead.
fn body_item(input: &mut Input<'_>) -> PResult<Process> {
    preceded(
        ws,
        alt((
            var_decl.map(Process::Decl),
            preceded(
                not(at_process_boundary),
                terminated(
                    choices,
                    (
                        ws,
                        alt((
                            at_process_boundary.void(),
                            cut_err(';')
                                .void()
                                .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
                        )),
                    ),
                ),
            ),
        )),
    )
    .parse_next(input)
}

/// Parse the `{...}` body of a process declaration.
///
/// Items ([`VarDecl`]s and process expressions) may be freely interspersed;
/// the body must contain at least one process expression (a body of only
/// variable declarations is rejected).
///
/// Only variable declarations are permitted as statements — assignments and
/// external calls belong in `evt` declarations.
fn process_body(input: &mut Input<'_>) -> PResult<Process> {
    let items: Vec<Process> = repeat(0.., body_item).parse_next(input)?;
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

/// Parse a parameter list `( ident ':' Type (',' ident ':' Type)* )?`.
/// Empty parens or omitted parens both yield an empty Vec.
fn param_list(input: &mut Input<'_>) -> PResult<Vec<(Type, String)>> {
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
fn process(input: &mut Input<'_>) -> PResult<Process> {
    let sep = terminated(
        (ws, reserved(symbol::SEQUENTIAL), ws),
        not(alt((preceded(ws, eof).value(()), at_process_boundary))),
    );
    let items: Vec<Process> = separated(1.., choices, sep).parse_next(input)?;
    Ok(if items.len() == 1 {
        items.into_iter().next().unwrap()
    } else {
        Process::Seq(items)
    })
}

/// Peek-only stop signal for the `process` loop. Succeeds without
/// consuming input when the `;`-separated body is about to end:
///
/// - A closing paren `)` — we're inside a parenthesised group.
/// - A closing brace `}` — we're at the end of a `proc { }` body.
fn at_process_boundary(input: &mut Input<'_>) -> PResult<()> {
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
fn choices(input: &mut Input<'_>) -> PResult<Process> {
    type Parts = (Vec<Process>, Option<Box<Process>>);
    cut_err(
        (
            separated(1.., guard, (ws, '[', ws, ']')),
            opt(preceded(
                (ws, reserved(keyword::DEFAULT)),
                guard.map(Box::new),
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
/// Full authority is the type checker (#107/#116/#117) — this only
/// rejects shapes that can never be boolean regardless of type info
/// (arithmetic/bitwise, integer literals, `sizeof`) at the **top node**;
/// arithmetic nested inside a comparison (`[a + b == c]`) is unaffected.
fn is_boolean_shaped(e: &Expr) -> bool {
    use crate::ast::{BinaryOp, Lit, UnaryOp};
    match &e.kind {
        ExprKind::Lit(Lit::Bool(_))
        | ExprKind::Var(_)
        | ExprKind::Call(_)
        | ExprKind::Field { .. } => true,
        ExprKind::Lit(_) | ExprKind::Sizeof(_) => false,
        ExprKind::Unary { op, .. } => matches!(op, UnaryOp::Not),
        ExprKind::Binary { op, .. } => matches!(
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
fn guard(input: &mut Input<'_>) -> PResult<Process> {
    alt((
        seq!(Process::Guard(
            delimited(
                (ws, '[', ws),
                cut_err(
                    parse_expr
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
            prefixed.map(Box::new),
        )),
        prefixed,
    ))
    .parse_next(input)
}

/// Parse a prefix expression: `(event '->')* atom` — zero or more
/// right-associative event prefixes, then an atom.
///
/// Flattened rather than recursive (`repeat` collecting a flat
/// `Vec<Event>`, then a plain loop folding it into the nested
/// `Process::Prefix` tree) instead of parsing one `event '->'` and
/// recursing into `prefixed` for the rest: a chain of event prefixes is a
/// flat list wearing a disguise, same as `expr::unary_expr`'s chained
/// operators, and shouldn't cost one Rust stack frame per `->`. `Process`
/// carries no span, so unlike `unary_expr` there's no per-level span to
/// reproduce — the fold alone is enough.
fn prefixed(input: &mut Input<'_>) -> PResult<Process> {
    ws.parse_next(input)?;
    let events: Vec<Event> =
        repeat(0.., terminated(event::parse, (ws, "->", ws))).parse_next(input)?;
    let base = atom.parse_next(input)?;
    Ok(events
        .into_iter()
        .rev()
        .fold(base, |acc, ev| Process::Prefix(ev, Box::new(acc))))
}

/// Parse an atomic process: `Skip`, `Div`, parens, or `Name(args)`.
///
/// This is the sole re-entry point for process nesting — its paren branch
/// is the only path back into `atom` (`ref_proc`'s params are bare
/// identifiers, not full process grammar), so it's guarded with
/// [`guard_depth`] against an adversarial `(((((...)))))`: unguarded, that
/// would grow the Rust call stack without bound through
/// `atom -> process -> choices -> guard -> prefixed -> atom`.
/// Caller is responsible for leading whitespace.
fn atom(input: &mut Input<'_>) -> PResult<Process> {
    // 40 (not 128 — see guard_depth's doc comment): this chain (atom ->
    // process -> choices -> guard -> prefixed -> atom) is measured to
    // reliably overflow the stack between 80 and 100 levels in a debug
    // build's default test-thread stack, well below the 128 that's safe
    // for expr::primary's much lighter chain. 40 leaves a comfortable
    // margin under the measured 80-level safe point.
    guard_depth(atom_inner, 40).parse_next(input)
}

fn atom_inner(input: &mut Input<'_>) -> PResult<Process> {
    alt((
        delimited(('(', ws), process, (ws, ')')),
        reserved(keyword::SKIP).value(Process::Skip),
        reserved(keyword::DIVERT).value(Process::Div),
        ref_proc,
    ))
    .parse_next(input)
}

/// Parse a process reference: `UIdent '(' (ident (',' ident)*)? ')'`.
/// The name must begin with an ASCII uppercase letter — this distinguishes
/// process references from computation-event names at parse time.
fn ref_proc(input: &mut Input<'_>) -> PResult<Process> {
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
    use crate::ast::{CommKind, Event, IrqKind};
    use crate::parser::lexer::new_input;

    fn parse_one_process(input: &str) -> ProcessDecl {
        let mut remaining = new_input(input);
        parse(&mut remaining).unwrap()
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
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_process_lowercase_name_rejected() {
        let input = "proc handler() { Skip; }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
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
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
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
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_bind_without_proc_rejected() {
        let input = "@bind(microkit.notified)\nevt handle: eth.go();";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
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
                Event::IEVENT {
                    irq,
                    kind: IrqKind::Await,
                },
                rest,
            ) => {
                assert_eq!(*irq, 159);
                match rest.as_ref() {
                    Process::ProcessRef { name, .. } => assert_eq!(name, "Handle_eth"),
                    other => panic!("expected ProcessRef, got {other:?}"),
                }
            }
            other => panic!("expected channel-recv prefix, got {other:?}"),
        }
    }

    #[test]
    fn test_event_prefix_chain_right_associative() {
        // Flattened parsing must reproduce the same right-associative
        // nesting the old recursive version gave: a -> b -> c -> Skip is
        // Prefix(a, Prefix(b, Prefix(c, Skip))), not left-nested.
        let sp = parse_one_process("proc Foo() { a -> b -> c -> Skip; }");
        match &sp.body {
            Process::Prefix(Event::CPEvent { name: n1, .. }, rest1) => {
                assert_eq!(n1, "a");
                match rest1.as_ref() {
                    Process::Prefix(Event::CPEvent { name: n2, .. }, rest2) => {
                        assert_eq!(n2, "b");
                        match rest2.as_ref() {
                            Process::Prefix(Event::CPEvent { name: n3, .. }, rest3) => {
                                assert_eq!(n3, "c");
                                assert!(matches!(rest3.as_ref(), Process::Skip));
                            }
                            other => panic!("expected 3rd-level Prefix, got {other:?}"),
                        }
                    }
                    other => panic!("expected 2nd-level Prefix, got {other:?}"),
                }
            }
            other => panic!("expected 1st-level Prefix, got {other:?}"),
        }
    }

    #[test]
    fn test_event_send() {
        let sp = parse_one_process("proc Send() { o2d!pkt -> Skip; }");
        match &sp.body {
            Process::Prefix(
                Event::CMEvent {
                    channel,
                    kind: CommKind::Send { expr },
                },
                _,
            ) => {
                assert_eq!(channel, "o2d");
                assert!(matches!(expr.kind, ExprKind::Var(ref n) if n == "pkt"));
            }
            other => panic!("expected channel-send prefix, got {other:?}"),
        }
    }

    #[test]
    fn test_irq_ack() {
        let sp = parse_one_process("proc AckIrq() { irq!42 -> Skip; }");
        match &sp.body {
            Process::Prefix(
                Event::IEVENT {
                    irq,
                    kind: IrqKind::Ack,
                },
                _,
            ) => {
                assert_eq!(*irq, 42);
            }
            other => panic!("expected IRQ ack prefix, got {other:?}"),
        }
    }

    #[test]
    fn test_irq_non_integer_payload_rejected() {
        // `irq` is reserved: payload must be an integer literal.
        let input = "proc Foo() { irq?bad -> Skip; }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_computation_event_prefix() {
        let sp = parse_one_process("proc Foo() { handle_irq -> Skip; }");
        match &sp.body {
            Process::Prefix(Event::CPEvent { name, carriers }, _) => {
                assert_eq!(name, "handle_irq");
                assert!(carriers.is_empty());
            }
            other => panic!("expected computation prefix, got {other:?}"),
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
            other => panic!("expected computation prefix, got {other:?}"),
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
            other => panic!("expected computation prefix, got {other:?}"),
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
            other => panic!("expected Choice, got {other:?}"),
        }
    }

    #[test]
    fn test_choice_unguarded_skip_rejected() {
        // Bare `Skip` / `Div` aren't admissible branches.
        let input = "proc Foo() { Skip [] Skip; }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_choice_guarded_atom_branches_allowed() {
        let sp = parse_one_process("proc Foo() { [a] Skip [] [b] Div; }");
        match &sp.body {
            Process::Choice {
                branches,
                default: None,
            } => assert_eq!(branches.len(), 2),
            other => panic!("expected Choice, got {other:?}"),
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
            other => panic!("expected Choice, got {other:?}"),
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
            other => panic!("expected Choice, got {other:?}"),
        }
    }

    #[test]
    fn test_choice_seq_branch_with_skip_first_rejected() {
        let input = "proc Foo() { (Skip; Bar()) [] Qux(); }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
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
            let mut remaining = new_input(bad);
            assert!(parse(&mut remaining).is_err(), "should reject {bad}");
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
            let mut remaining = new_input(ok);
            assert!(parse(&mut remaining).is_ok(), "should accept {ok}");
        }
    }

    #[test]
    fn test_guard() {
        let sp = parse_one_process("proc Foo() { [rx] Skip; }");
        match &sp.body {
            Process::Guard(_, _) => {}
            other => panic!("expected Guard, got {other:?}"),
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
            other => panic!("expected ProcessRef, got {other:?}"),
        }
    }

    #[test]
    fn test_process_ref_lowercase_rejected() {
        // Lowercase names are computation events, not process references.
        let input = "proc Foo() { notified(); }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_process_ref_with_arg() {
        let sp = parse_one_process("proc Foo() { Reply(pkt); }");
        match &sp.body {
            Process::ProcessRef { name, params } => {
                assert_eq!(name, "Reply");
                assert_eq!(params, &vec!["pkt".to_string()]);
            }
            other => panic!("expected ProcessRef, got {other:?}"),
        }
    }

    #[test]
    fn test_multi_item_body() {
        let sp = parse_one_process("proc Notified() { irq?159 -> Handle_eth(); Notified(); }");
        match sp.body {
            Process::Seq(items) => assert_eq!(items.len(), 2),
            other => panic!("expected Seq, got {other:?}"),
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
            other => panic!("expected Choice with default, got {other:?}"),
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
            other => panic!("expected Seq, got {other:?}"),
        }
    }

    #[test]
    fn test_decl_only_body_rejected() {
        // A body of only variable declarations is rejected (no process expression).
        let input = "proc Foo() { x: int; }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_call_stmt_in_body_rejected() {
        // Function calls are not allowed directly in a proc body.
        let input = "proc Foo() { eth.go(); }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_missing_proc_keyword_rejected() {
        let input = "Foo() = Skip;";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_empty_body_rejected() {
        let input = "proc Foo() { }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    #[test]
    fn test_lowercase_name_rejected() {
        let input = "proc foo() { Skip; }";
        let mut remaining = new_input(input);
        assert!(parse(&mut remaining).is_err());
    }

    // --- Recursion-depth guard (#297) ---

    #[test]
    fn test_deep_paren_nesting_rejected_cleanly() {
        // Well past guard_depth's MAX_DEPTH (128) — must fail with a
        // clean parse error, not overflow the stack.
        let depth = 300;
        let body = format!("{}Skip{}", "(".repeat(depth), ")".repeat(depth));
        let src = format!("proc Foo() {{ {body}; }}");
        let mut remaining = new_input(&src);
        let err = parse(&mut remaining).expect_err("deeply nested process should be rejected");
        let msg = err.to_string().to_lowercase();
        assert!(
            msg.contains("nest"),
            "expected a nesting-depth message, got: {msg}"
        );
    }

    #[test]
    fn test_long_flat_process_still_parses() {
        // Many *sequential* (not nested) process references — atom is
        // called once per item, flatly, so live depth never exceeds 1
        // regardless of how many items there are.
        let n = 2000;
        let body = vec!["P()"; n].join(";");
        let src = format!("proc Foo() {{ {body}; }}");
        let mut remaining = new_input(&src);
        assert!(parse(&mut remaining).is_ok());
    }
}
