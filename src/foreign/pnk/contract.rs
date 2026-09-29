//! Contract terms: the Viper-annotation subset fic understands, and the
//! deterministic *retval* it derives for the UPPAAL model.
//!
//! pancake2viper accepts the full Viper assertion language. fic reads only
//! what it can turn into a model update or guard: integer and boolean
//! literals, parameters, `retval`, `old(…)`, arithmetic (`+ - * / %`),
//! comparisons, boolean connectives (`! && ||`) and the conditional operator
//! `c ? a : b`. Permissions, quantifiers, `heap`, implication, function calls
//! and bit operations are rejected with a message naming the construct.
//!
//! A contract's deterministic value is the `E` of its unique `ensures
//! retval == E` clause (or `E == retval`), with `E` over parameters and the
//! `.fis` constants (which the model declares by name). `uppaal::lower`
//! renders `requires`/`retval` as one declared function per export —
//! `assert`s then the `return` — with `Term::to_uppaal`'s parameter names
//! doubling as the function's own formal parameters; no call-site
//! substitution. This is contract extraction, not summarisation: fic trusts
//! and mechanically translates what the contract already states, rather
//! than deriving anything by its own analysis — "summary" is reserved for a
//! future, genuinely inferential approach (#149).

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
            delimited(("old", ws, '(', ws), term, (ws, ')')).map(|t| Term::Old(Box::new(t))),
            identifier.map(|name: &str| match name {
                "true" => Term::Bool(true),
                "false" => Term::Bool(false),
                "retval" => Term::RetVal,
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

fn cmp(input: &mut Input<'_>) -> PResult<Term> {
    let lhs = add(input)?;
    // Longest symbols first so `<=` is not read as `<` then `=`.
    let tail = opt((op(&["==", "!=", "<=", ">=", "<", ">"]), add)).parse_next(input)?;
    Ok(match tail {
        Some((sym, rhs)) => Term::binary(sym, lhs, rhs),
        None => lhs,
    })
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
    let has_word = |w: &str| {
        text.match_indices(w).any(|(i, _)| {
            let before = text[..i].chars().next_back();
            let after = text[i + w.len()..].chars().next();
            !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    if text.contains("<==>") {
        return Some("equivalence `<==>`".into());
    }
    if text.contains("==>") {
        return Some("implication `==>`".into());
    }
    for kw in ["forall", "exists"] {
        if has_word(kw) {
            return Some(format!("the quantifier `{kw}`"));
        }
    }
    for kw in ["acc", "heap", "unfolding", "result", "perm", "let"] {
        if has_word(kw) {
            return Some(format!(
                "`{kw}` (permissions, heap and Viper functions are not modelled)"
            ));
        }
    }
    for sym in ["<=+", ">=+", "<+", ">+"] {
        if text.contains(sym) {
            return Some(format!("the unsigned comparison `{sym}`"));
        }
    }
    for sym in ["<<", ">>", "^"] {
        if text.contains(sym) {
            return Some(format!("the bit operator `{sym}`"));
        }
    }
    let single = |c: char| {
        text.char_indices()
            .any(|(i, ch)| ch == c && !text[..i].ends_with(c) && !text[i + 1..].starts_with(c))
    };
    if single('&') {
        return Some("the bit operator `&`".into());
    }
    if single('|') {
        return Some("the bit operator `|`".into());
    }
    // A call: identifier (other than `old`) followed by `(`.
    let mut rest = text;
    while let Some(pos) = rest.find('(') {
        let head = rest[..pos].trim_end();
        let ident: String = head
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if !ident.is_empty() && ident != "old" {
            return Some(format!("a call to `{ident}(…)`"));
        }
        rest = &rest[pos + 1..];
    }
    None
}

/// Parse one contract clause (the text after `requires`/`ensures`).
pub fn parse_term(text: &str) -> Result<Term> {
    if let Some(what) = unsupported_construct(text) {
        bail!(
            "contract clause `{}` uses {what}, which is outside fic's contract subset \
             (arithmetic, comparisons, `! && ||`, `? :`, `old(…)`, `retval`, parameters)",
            text.trim()
        );
    }
    delimited(ws, term, ws)
        .parse(Input::new(text))
        .map_err(|e| {
            anyhow!(
                "cannot parse contract clause `{}` at offset {} \
                 (fic supports arithmetic, comparisons, `! && ||`, `? :`, `old(…)`, `retval`, parameters)",
                text.trim(),
                e.offset()
            )
        })
}

// ============================================================================
// Function contracts
// ============================================================================

/// Build and check the contract of a Pancake function from its
/// `requires`/`ensures` annotations; any other annotation is the verifier's
/// and is not read. `consts` are the `.fis` constants a clause may name
/// besides the parameters.
///
/// Viper's syntax stops here: what comes out is the language-neutral
/// [`FnContract`], and deriving its deterministic return value is
/// [`FnContract::from_clauses`]'s job.
///
/// # Errors
///
/// A clause outside the subset; an identifier that is neither a parameter
/// nor a constant (Pancake globals and the heap are not modelled); or a
/// contract the shared checks reject.
pub fn from_foreign(func: &ForeignFn, consts: &[&str]) -> Result<FnContract> {
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| p.name.clone().unwrap_or_default())
        .collect();
    let mut requires = Vec::new();
    let mut ensures = Vec::new();
    let mut clause_texts = Vec::new();

    for annotation in &func.annotations {
        let text = annotation.text.as_str();
        if let Some(rest) = clause(text, "requires") {
            let t = parse_term(rest).map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
            check_identifiers(&func.name, rest, &t, &params, consts)?;
            clause_texts.push(format!("requires {}", rest.trim()));
            requires.push(t);
        } else if let Some(rest) = clause(text, "ensures") {
            let t = parse_term(rest).map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
            check_identifiers(&func.name, rest, &t, &params, consts)?;
            clause_texts.push(format!("ensures {}", rest.trim()));
            ensures.push(t);
        }
    }

    FnContract::from_clauses(
        func.name.clone(),
        params,
        requires,
        ensures,
        clause_texts,
        func.impurity.clone(),
    )
}

/// The clause text after `keyword`, when the annotation is that kind.
fn clause<'a>(text: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(keyword)?;
    rest.starts_with(char::is_whitespace).then_some(rest)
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
                 nor a `.fis` constant (Pancake globals and the heap are outside fic's contract subset)",
                text.trim()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(name: &str, params: &[&str], requires: &[&str], ensures: &[&str]) -> ForeignFn {
        use crate::foreign::{Annotation, ForeignParam, ForeignType};
        let annotate = |kind: &str, texts: &[&str]| -> Vec<Annotation> {
            texts
                .iter()
                .map(|t| Annotation {
                    text: format!("{kind} {t}"),
                    span: 0..0,
                })
                .collect()
        };
        ForeignFn {
            name: name.to_string(),
            params: params
                .iter()
                .map(|p| ForeignParam {
                    name: Some((*p).to_string()),
                    ty: ForeignType::Word,
                })
                .collect(),
            ret: ForeignType::Word,
            variadic: false,
            span: 0..0,
            annotations: annotate("requires", requires)
                .into_iter()
                .chain(annotate("ensures", ensures))
                .collect(),
            impurity: None,
        }
    }

    /// A term as a fully parenthesised string, so the precedence
    /// assertions below stay readable. The model's own printer lives in
    /// `uppaal::decl`; this is the grammar's test, not the backend's.
    fn shape(t: &Term) -> String {
        match t {
            Term::Int(n) => n.to_string(),
            Term::Bool(b) => b.to_string(),
            Term::Param(name) => name.clone(),
            Term::RetVal => "retval".to_string(),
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

    #[test]
    fn precedence_and_rendering() {
        let t = parse_term("1 + 2 * 3").unwrap();
        assert_eq!(shape(&t), "(1) + ((2) * (3))");
        let t = parse_term("0 <= r && r < 5").unwrap();
        assert_eq!(shape(&t), "((0) <= (r)) && ((r) < (5))");
        let t = parse_term("a - b - c").unwrap();
        assert_eq!(shape(&t), "((a) - (b)) - (c)");
        let t = parse_term("!(x == 1) || y >= 2").unwrap();
        assert_eq!(shape(&t), "(!((x) == (1))) || ((y) >= (2))");
        let t = parse_term("-x + 0x10").unwrap();
        assert_eq!(shape(&t), "(-(x)) + (16)");
        let t = parse_term(" old(r) + 1 ").unwrap();
        assert_eq!(shape(&t), "(r) + (1)");
        let t = parse_term("c ? true : false").unwrap();
        assert_eq!(shape(&t), "(c) ? (true) : (false)");
    }

    #[test]
    fn multiline_clause_parses() {
        let t = parse_term("0 <= r &&\n     r < 10").unwrap();
        assert_eq!(shape(&t), "((0) <= (r)) && ((r) < (10))");
    }

    #[test]
    fn unsupported_constructs_are_named() {
        let err = parse_term("forall i: Int :: i >= 0")
            .unwrap_err()
            .to_string();
        assert!(err.contains("quantifier `forall`"), "{err}");
        let err = parse_term("acc(heap[0])").unwrap_err().to_string();
        assert!(err.contains("`acc`"), "{err}");
        let err = parse_term("x ==> y").unwrap_err().to_string();
        assert!(err.contains("implication"), "{err}");
        let err = parse_term("f(x) == 1").unwrap_err().to_string();
        assert!(err.contains("call to `f(…)`"), "{err}");
        let err = parse_term("x & 1").unwrap_err().to_string();
        assert!(err.contains("bit operator `&`"), "{err}");
        let err = parse_term("x <+ y").unwrap_err().to_string();
        assert!(err.contains("unsigned comparison"), "{err}");
        assert!(parse_term("1 +").is_err());
        assert!(parse_term("(1").is_err());
    }

    #[test]
    fn retval_is_the_unique_ensures_equation() {
        let c = from_foreign(
            &func("tally", &["r"], &["0 <= r && r < 5"], &["retval == r + 1"]),
            &[],
        )
        .unwrap();
        assert_eq!(shape(c.retval.as_ref().unwrap()), "(r) + (1)");
        assert_eq!(
            c.clause_texts,
            vec!["requires 0 <= r && r < 5", "ensures retval == r + 1"]
        );

        // Flipped equation and old() are fine.
        let c = from_foreign(&func("f", &["r"], &[], &["old(r) * 2 == retval"]), &[]).unwrap();
        assert_eq!(shape(&c.retval.unwrap()), "(r) * (2)");

        // A range alone gives no deterministic retval.
        let c = from_foreign(
            &func("poll", &[], &[], &["0 <= retval && retval <= 1"]),
            &[],
        )
        .unwrap();
        assert!(c.retval.is_none());

        // Two equations are ambiguous.
        let err = from_foreign(
            &func("f", &["r"], &[], &["retval == r", "retval == r + 0"]),
            &[],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("two `ensures retval == …`"), "{err}");
    }

    #[test]
    fn identifiers_must_be_parameters_and_retval_only_in_ensures() {
        let err = from_foreign(&func("f", &["r"], &[], &["retval == r + g"]), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("`g`, which is neither a parameter"), "{err}");
        let err = from_foreign(&func("f", &["r"], &["retval > 0"], &[]), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("only exists after the call"), "{err}");
    }
}
