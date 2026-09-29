//! The ACSL subset fic reads, and the [`FnContract`] it builds from it.
//!
//! ACSL is C's contract language and the one Frama-C checks. This module is
//! its reader, the counterpart of `foreign::pnk::contract` for Viper: it
//! takes the clauses of a function contract and parses them into the
//! language-neutral [`Term`]s of [`crate::foreign::contract`], which derives
//! the deterministic return value the model uses.
//!
//! The subset is the same shape as Pancake's — integer and boolean
//! literals, parameters, the return value, arithmetic, comparisons, `! &&
//! ||` and `c ? a : b` — spelled ACSL's way:
//!
//! | Viper | ACSL |
//! |---|---|
//! | `retval` | `\result` |
//! | `old(e)` | `\old(e)` |
//! | `requires 0 <= r && r < N` | `requires 0 <= r < N;` (chained, and clauses end in `;`) |
//!
//! Chained comparisons are genuine ACSL, not a C expression, and are read
//! as the conjunction they abbreviate: `0 <= r < N` is `0 <= r && r < N`.
//!
//! An `assigns` clause is read only for what it says about purity:
//! `assigns \nothing;` marks the function side-effect free, which is what
//! lets it appear in a guard. Anything else — quantifiers, `\valid`, memory
//! predicates, implication, labels — is outside the subset and is reported
//! by name rather than silently dropped, so a contract never seems to have
//! been read when it was not.

use anyhow::{anyhow, bail, Result};
use winnow::ascii::{digit1, hex_digit1, multispace0};
use winnow::combinator::{alt, delimited, opt, preceded, repeat};
use winnow::error::{ContextError, ErrMode};
use winnow::prelude::*;
use winnow::token::{literal, one_of, take_while};

use crate::foreign::contract::{FnContract, Term, UnaryOp};
use crate::foreign::ForeignFn;
use crate::parser::{Input, PResult};

/// The error type behind [`PResult`], spelled out for `impl Parser` bounds.
type PErr = ErrMode<ContextError>;

// ============================================================================
// Grammar
// ============================================================================

fn ws<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    multispace0.parse_next(input)
}

/// One of `symbols` (tried in order, so list longer symbols first),
/// surrounded by optional whitespace.
fn op<'i>(symbols: &'static [&'static str]) -> impl Parser<Input<'i>, &'i str, PErr> {
    move |input: &mut Input<'i>| {
        delimited(
            ws,
            |i: &mut Input<'i>| {
                for s in symbols {
                    let matched: PResult<&str> = literal(*s).parse_next(i);
                    if let Ok(matched) = matched {
                        return Ok(matched);
                    }
                }
                Err(ErrMode::Backtrack(ContextError::new()))
            },
            ws,
        )
        .parse_next(input)
    }
}

fn identifier<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    (
        one_of(|c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
        .parse_next(input)
}

fn integer(input: &mut Input<'_>) -> PResult<Term> {
    alt((
        preceded("0x", hex_digit1).try_map(|h: &str| i128::from_str_radix(h, 16)),
        digit1.try_map(|d: &str| d.parse::<i128>()),
    ))
    .map(Term::Int)
    .parse_next(input)
}

fn atom(input: &mut Input<'_>) -> PResult<Term> {
    delimited(
        ws,
        alt((
            delimited(('(', ws), term, (ws, ')')),
            integer,
            // ACSL's built-ins are backslash-prefixed, so they can never
            // collide with a C identifier.
            delimited((r"\old", ws, '(', ws), term, (ws, ')')).map(|t| Term::Old(Box::new(t))),
            literal(r"\result").map(|_| Term::RetVal),
            literal(r"\true").map(|_| Term::Bool(true)),
            literal(r"\false").map(|_| Term::Bool(false)),
            identifier.map(|name: &str| match name {
                "true" => Term::Bool(true),
                "false" => Term::Bool(false),
                other => Term::Param(other.to_string()),
            }),
        )),
        ws,
    )
    .parse_next(input)
}

fn unary(input: &mut Input<'_>) -> PResult<Term> {
    alt((
        preceded(op(&["!"]), unary).map(|t| Term::Unary {
            op: UnaryOp::Not,
            operand: Box::new(t),
        }),
        preceded(op(&["-"]), unary).map(|t| Term::Unary {
            op: UnaryOp::Neg,
            operand: Box::new(t),
        }),
        atom,
    ))
    .parse_next(input)
}

fn left_assoc<'i>(
    input: &mut Input<'i>,
    operand: fn(&mut Input<'i>) -> PResult<Term>,
    symbols: &'static [&'static str],
) -> PResult<Term> {
    let first = operand(input)?;
    repeat(0.., (op(symbols), operand))
        .fold(
            move || first.clone(),
            |acc, (sym, rhs): (&str, Term)| Term::binary(sym, acc, rhs),
        )
        .parse_next(input)
}

fn mul(input: &mut Input<'_>) -> PResult<Term> {
    left_assoc(input, unary, &["*", "/", "%"])
}

fn add(input: &mut Input<'_>) -> PResult<Term> {
    left_assoc(input, mul, &["+", "-"])
}

/// A comparison, possibly chained. ACSL reads `a <= b < c` as the
/// conjunction `a <= b && b < c`, so the operand between two operators is
/// shared — and duplicated here, which is sound because the subset has no
/// calls and so no repeated effect.
fn cmp(input: &mut Input<'_>) -> PResult<Term> {
    let first = add(input)?;
    // Longest symbols first so `<=` is not read as `<` then `=`.
    let rest: Vec<(&str, Term)> =
        repeat(0.., (op(&["==", "!=", "<=", ">=", "<", ">"]), add)).parse_next(input)?;
    if rest.is_empty() {
        return Ok(first);
    }
    let mut lhs = first;
    let mut conjuncts = Vec::with_capacity(rest.len());
    for (sym, rhs) in rest {
        conjuncts.push(Term::binary(sym, lhs, rhs.clone()));
        lhs = rhs;
    }
    let mut out = conjuncts.remove(0);
    for c in conjuncts {
        out = Term::binary("&&", out, c);
    }
    Ok(out)
}

fn and(input: &mut Input<'_>) -> PResult<Term> {
    left_assoc(input, cmp, &["&&"])
}

fn or(input: &mut Input<'_>) -> PResult<Term> {
    left_assoc(input, and, &["||"])
}

fn term(input: &mut Input<'_>) -> PResult<Term> {
    let cond = or(input)?;
    let arms = opt((preceded(op(&["?"]), term), preceded(op(&[":"]), term))).parse_next(input)?;
    Ok(match arms {
        Some((then, els)) => Term::Ternary {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        },
        None => cond,
    })
}

/// Name the first construct outside fic's subset, for a targeted message.
fn unsupported_construct(text: &str) -> Option<String> {
    const BUILTINS: &[(&str, &str)] = &[
        (r"\forall", "a universal quantifier"),
        (r"\exists", "an existential quantifier"),
        (r"\valid", "a memory-validity predicate"),
        (r"\valid_read", "a memory-validity predicate"),
        (r"\separated", "a separation predicate"),
        (r"\at", "a labelled value"),
        (r"\sum", "a sum"),
        (r"\let", "a local binding"),
        (r"\lambda", "a lambda"),
        (r"\nothing", "an assigns target"),
    ];
    for (needle, what) in BUILTINS {
        if text.contains(needle) {
            return Some(format!("{what} (`{needle}`)"));
        }
    }
    if text.contains("==>") {
        return Some("an implication (`==>`)".to_string());
    }
    if text.contains("<==>") {
        return Some("an equivalence (`<==>`)".to_string());
    }
    None
}

/// Parse one ACSL clause body (the text after `requires` / `ensures`, with
/// its terminating `;` already removed).
///
/// # Errors
///
/// A construct outside fic's subset, or text the grammar cannot consume in
/// full.
pub fn parse_term(text: &str) -> Result<Term> {
    if let Some(what) = unsupported_construct(text) {
        bail!(
            "clause `{}` uses {what}, which is outside fic's contract subset",
            text.trim()
        );
    }
    delimited(ws, term, ws)
        .parse(Input::new(text))
        .map_err(|e| {
            anyhow!(
                "cannot parse clause `{}` at offset {} (fic supports arithmetic, comparisons, \
                 `! && ||`, `? :`, `\\old(…)`, `\\result`, parameters)",
                text.trim(),
                e.offset()
            )
        })
}

// ============================================================================
// Function contracts
// ============================================================================

/// One clause of a function contract, as the reader found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    /// The clause keyword: `requires`, `ensures`, `assigns`, …
    pub keyword: String,
    /// Everything after the keyword, without the terminating `;`.
    pub body: String,
}

/// Split an ACSL annotation block into clauses.
///
/// Takes the text *inside* `/*@ … */`, with or without leading `@` on
/// continuation lines, and returns one [`Clause`] per `;`-terminated
/// clause. A clause whose keyword fic does not read is still returned —
/// deciding what to do with it is the caller's.
pub fn clauses(text: &str) -> Vec<Clause> {
    // Continuation lines conventionally start with `@`; strip it so a
    // clause can span lines.
    let cleaned: String = text
        .lines()
        .map(|l| l.trim().strip_prefix('@').unwrap_or_else(|| l.trim()))
        .collect::<Vec<_>>()
        .join(" ");

    cleaned
        .split(';')
        .filter_map(|clause| {
            let clause = clause.trim();
            if clause.is_empty() {
                return None;
            }
            let (keyword, body) = clause.split_once(char::is_whitespace)?;
            Some(Clause {
                keyword: keyword.to_string(),
                body: body.trim().to_string(),
            })
        })
        .collect()
}

/// Build and check the contract of a C function from its ACSL annotations.
///
/// `consts` are the `.fis` constants a clause may name besides the
/// parameters — the same rule Pancake's reader applies, and what lets an
/// ACSL bound reference the generated `<project>_types.h` constant rather
/// than a second copy of it.
///
/// Purity comes from `assigns`: `assigns \nothing;` says the function has
/// no side effect, and anything else says it has one. A function with no
/// `assigns` clause at all is treated as impure — ACSL's own default is
/// that an unspecified `assigns` allows everything, and a guard is the one
/// place where being wrong about this would matter.
///
/// # Errors
///
/// A clause outside the subset; an identifier that is neither a parameter
/// nor a constant; or a contract the shared checks reject.
pub fn from_foreign(func: &ForeignFn, consts: &[&str]) -> Result<FnContract> {
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| p.name.clone().unwrap_or_default())
        .collect();
    let mut requires = Vec::new();
    let mut ensures = Vec::new();
    let mut clause_texts = Vec::new();
    let mut assigns: Option<String> = None;

    for annotation in &func.annotations {
        for clause in clauses(&annotation.text) {
            match clause.keyword.as_str() {
                "requires" | "ensures" => {
                    let t = parse_term(&clause.body)
                        .map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
                    check_identifiers(&func.name, &clause.body, &t, &params, consts)?;
                    clause_texts.push(format!("{} {}", clause.keyword, clause.body));
                    if clause.keyword == "requires" {
                        requires.push(t);
                    } else {
                        ensures.push(t);
                    }
                }
                "assigns" => assigns = Some(clause.body.clone()),
                // Behaviours, `terminates`, `exits`, `allocates`: the
                // verifier's, not the model's.
                _ => {}
            }
        }
    }

    let impurity = match assigns.as_deref().map(str::trim) {
        Some(r"\nothing") => None,
        Some(targets) => Some(format!("it assigns `{targets}`")),
        None => Some("it has no `assigns` clause, so it may write anything".to_string()),
    };

    FnContract::from_clauses(
        func.name.clone(),
        params,
        requires,
        ensures,
        clause_texts,
        impurity,
    )
}

fn check_identifiers(
    fn_name: &str,
    text: &str,
    t: &Term,
    params: &[String],
    consts: &[&str],
) -> Result<()> {
    for id in t.identifiers() {
        if !params.iter().any(|p| p == id) && !consts.contains(&id) {
            bail!(
                "function `{fn_name}`: clause `{}` refers to `{id}`, which is neither a parameter \
                 nor a `.fis` constant (globals and the heap are outside fic's contract subset)",
                text.trim()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::{Annotation, ForeignParam, ForeignType};

    /// A term as a fully parenthesised string, so the assertions below stay
    /// readable. The model's own printer lives in `uppaal::decl`.
    fn shape(t: &Term) -> String {
        match t {
            Term::Int(n) => n.to_string(),
            Term::Bool(b) => b.to_string(),
            Term::Param(name) => name.clone(),
            Term::RetVal => r"\result".to_string(),
            Term::Old(inner) => shape(inner),
            Term::Unary { op, operand } => {
                let sym = match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                };
                format!("{sym}({})", shape(operand))
            }
            Term::Binary { op, lhs, rhs } => {
                format!("({}) {} ({})", shape(lhs), op.symbol(), shape(rhs))
            }
            Term::Ternary { cond, then, els } => {
                format!("({}) ? ({}) : ({})", shape(cond), shape(then), shape(els))
            }
        }
    }

    fn func(name: &str, params: &[&str], annotation: &str) -> ForeignFn {
        ForeignFn {
            name: name.to_string(),
            params: params
                .iter()
                .map(|p| ForeignParam {
                    name: Some((*p).to_string()),
                    ty: ForeignType::Scalar("int".to_string()),
                })
                .collect(),
            ret: ForeignType::Scalar("int".to_string()),
            variadic: false,
            span: 0..0,
            annotations: vec![Annotation {
                text: annotation.to_string(),
                span: 0..0,
            }],
            impurity: None,
        }
    }

    #[test]
    fn acsl_spellings_of_the_return_value_and_entry_value() {
        let t = parse_term(r"\result == \old(r) + 1").unwrap();
        assert_eq!(shape(&t), r"(\result) == ((r) + (1))");
    }

    #[test]
    fn a_chained_comparison_is_the_conjunction_it_abbreviates() {
        let t = parse_term("0 <= r < ROUNDS").unwrap();
        assert_eq!(shape(&t), "((0) <= (r)) && ((r) < (ROUNDS))");
    }

    #[test]
    fn precedence_matches_c() {
        assert_eq!(
            shape(&parse_term("1 + 2 * 3").unwrap()),
            "(1) + ((2) * (3))"
        );
        assert_eq!(
            shape(&parse_term("a - b - c").unwrap()),
            "((a) - (b)) - (c)"
        );
        assert_eq!(
            shape(&parse_term("!(x == 1) || y >= 2").unwrap()),
            "(!((x) == (1))) || ((y) >= (2))"
        );
        assert_eq!(shape(&parse_term("c ? 1 : 0").unwrap()), "(c) ? (1) : (0)");
    }

    #[test]
    fn constructs_outside_the_subset_are_named() {
        let err = parse_term(r"\forall integer i; 0 <= i")
            .unwrap_err()
            .to_string();
        assert!(err.contains("universal quantifier"), "{err}");
        let err = parse_term("a ==> b").unwrap_err().to_string();
        assert!(err.contains("implication"), "{err}");
        let err = parse_term(r"\valid(p)").unwrap_err().to_string();
        assert!(err.contains("memory-validity"), "{err}");
    }

    #[test]
    fn a_block_splits_into_clauses_across_lines() {
        let found =
            clauses("requires 0 <= r;\n  @ ensures \\result == r + 1;\n  @ assigns \\nothing;");
        assert_eq!(
            found,
            vec![
                Clause {
                    keyword: "requires".into(),
                    body: "0 <= r".into()
                },
                Clause {
                    keyword: "ensures".into(),
                    body: r"\result == r + 1".into()
                },
                Clause {
                    keyword: "assigns".into(),
                    body: r"\nothing".into()
                },
            ]
        );
    }

    #[test]
    fn a_contract_yields_its_deterministic_return_value() {
        let c = from_foreign(
            &func(
                "tally",
                &["r"],
                "requires 0 <= r < ROUNDS;\n@ ensures \\result == r + 1;\n@ assigns \\nothing;",
            ),
            &["ROUNDS"],
        )
        .expect("contract builds");
        assert_eq!(shape(c.retval.as_ref().unwrap()), "(r) + (1)");
        assert_eq!(c.requires.len(), 1);
        assert_eq!(
            c.clause_texts,
            vec!["requires 0 <= r < ROUNDS", r"ensures \result == r + 1"]
        );
        assert!(c.impurity.is_none(), "assigns \\nothing is pure");
    }

    #[test]
    fn purity_comes_from_assigns() {
        let impure = from_foreign(&func("touch", &[], r"assigns count;"), &["count"]).unwrap();
        assert_eq!(impure.impurity.as_deref(), Some("it assigns `count`"));

        let unspecified = from_foreign(&func("log", &[], "ensures \\result == 0;"), &[]).unwrap();
        assert!(
            unspecified
                .impurity
                .as_deref()
                .is_some_and(|w| w.contains("no `assigns` clause")),
            "an unspecified assigns must not read as pure"
        );
    }

    #[test]
    fn an_unknown_identifier_is_rejected() {
        let err = from_foreign(&func("f", &["r"], "ensures \\result == r + g;"), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("`g`, which is neither a parameter"), "{err}");
    }
}
