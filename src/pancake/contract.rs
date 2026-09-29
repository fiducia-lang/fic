//! Contract terms: the Viper-annotation subset fic understands, and the
//! deterministic *summary* it derives for the UPPAAL model.
//!
//! pancake2viper accepts the full Viper assertion language. fic reads only
//! what it can turn into a model update or guard: integer and boolean
//! literals, parameters, `retval`, `old(…)`, arithmetic (`+ - * / %`),
//! comparisons, boolean connectives (`! && ||`) and the conditional operator
//! `c ? a : b`. Permissions, quantifiers, `heap`, implication, function calls
//! and bit operations are rejected with a message naming the construct.
//!
//! A function's summary is the `E` of its unique `ensures retval == E`
//! clause (or `E == retval`), with `E` over parameters and the `.fis`
//! constants (which the model declares by name). At a call site
//! `alias.f(args)` the model substitutes the rendered arguments for the
//! parameters: `rounds = io.tally(rounds)` becomes `rounds = (rounds) + (1);`
//! and a guard `[io.keep_playing(rounds)]` whose summary is `(r < 5 ? 1 : 0)`
//! becomes `(rounds) < (5)`.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Result};
use winnow::ascii::{digit1, hex_digit1, multispace0};
use winnow::combinator::{alt, delimited, opt, preceded, repeat};
use winnow::error::{ContextError, ErrMode};
use winnow::prelude::*;
use winnow::token::{literal, one_of, take_while};

use crate::foreign::ForeignFn;
use crate::parser::{Input, PResult};

/// The error type behind [`PResult`], spelled out for `impl Parser` bounds.
type PErr = ErrMode<ContextError>;

/// Unary operators of the contract subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Boolean negation `!`.
    Not,
    /// Arithmetic negation `-`.
    Neg,
}

/// Binary operators of the contract subset.
#[allow(missing_docs)] // arithmetic, comparison and boolean operators, named after their symbols
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    fn from_symbol(s: &str) -> Self {
        match s {
            "+" => BinOp::Add,
            "-" => BinOp::Sub,
            "*" => BinOp::Mul,
            "/" => BinOp::Div,
            "%" => BinOp::Mod,
            "==" => BinOp::Eq,
            "!=" => BinOp::Ne,
            "<" => BinOp::Lt,
            "<=" => BinOp::Le,
            ">" => BinOp::Gt,
            ">=" => BinOp::Ge,
            "&&" => BinOp::And,
            "||" => BinOp::Or,
            _ => unreachable!("operator alternatives are exhaustive"),
        }
    }
}

/// A contract expression in fic's subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    /// Integer literal.
    Int(i128),
    /// Boolean literal.
    Bool(bool),
    /// An identifier — a parameter once the contract is checked.
    Param(String),
    /// The function's return value.
    RetVal,
    /// `old(t)`: the value at entry. Parameters are immutable from the
    /// caller's point of view, so `old(p)` renders as `p`.
    Old(Box<Term>),
    /// `!t` / `-t`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        operand: Box<Term>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinOp,
        /// Left operand.
        lhs: Box<Term>,
        /// Right operand.
        rhs: Box<Term>,
    },
    /// `cond ? then : els`.
    Ternary {
        /// The condition.
        cond: Box<Term>,
        /// Value when the condition holds.
        then: Box<Term>,
        /// Value otherwise.
        els: Box<Term>,
    },
}

impl Term {
    fn binary(op: &str, lhs: Term, rhs: Term) -> Term {
        Term::Binary {
            op: BinOp::from_symbol(op),
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    /// `true` if the term mentions `retval`.
    pub fn mentions_retval(&self) -> bool {
        match self {
            Term::RetVal => true,
            Term::Int(_) | Term::Bool(_) | Term::Param(_) => false,
            Term::Old(t) | Term::Unary { operand: t, .. } => t.mentions_retval(),
            Term::Binary { lhs, rhs, .. } => lhs.mentions_retval() || rhs.mentions_retval(),
            Term::Ternary { cond, then, els } => {
                cond.mentions_retval() || then.mentions_retval() || els.mentions_retval()
            }
        }
    }

    /// Every identifier the term mentions, in first-occurrence order.
    pub fn identifiers(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_identifiers(&mut out);
        out
    }

    fn collect_identifiers<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Term::Param(name) => {
                if !out.contains(&name.as_str()) {
                    out.push(name);
                }
            }
            Term::Int(_) | Term::Bool(_) | Term::RetVal => {}
            Term::Old(t) | Term::Unary { operand: t, .. } => t.collect_identifiers(out),
            Term::Binary { lhs, rhs, .. } => {
                lhs.collect_identifiers(out);
                rhs.collect_identifiers(out);
            }
            Term::Ternary { cond, then, els } => {
                cond.collect_identifiers(out);
                then.collect_identifiers(out);
                els.collect_identifiers(out);
            }
        }
    }

    /// Render as a UPPAAL expression, substituting `args` (parameter name →
    /// already-rendered argument text) for parameters. Every binary node is
    /// parenthesised — structure-faithful, like the model's own
    /// expression printer — so substituted arguments can never re-associate.
    pub fn to_uppaal(&self, args: &HashMap<&str, String>) -> String {
        match self {
            Term::Int(n) => n.to_string(),
            Term::Bool(b) => b.to_string(),
            Term::Param(name) => args
                .get(name.as_str())
                .cloned()
                .unwrap_or_else(|| name.clone()),
            Term::RetVal => "retval".to_string(),
            Term::Old(t) => t.to_uppaal(args),
            Term::Unary { op, operand } => {
                let sym = match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                };
                format!("{sym}({})", operand.to_uppaal(args))
            }
            Term::Binary { op, lhs, rhs } => format!(
                "({}) {} ({})",
                lhs.to_uppaal(args),
                op.symbol(),
                rhs.to_uppaal(args)
            ),
            Term::Ternary { cond, then, els } => format!(
                "({}) ? ({}) : ({})",
                cond.to_uppaal(args),
                then.to_uppaal(args),
                els.to_uppaal(args)
            ),
        }
    }

    /// Render a summary used in boolean position (a guard). A word-valued
    /// predicate written as `c ? 1 : 0` becomes plain `c`; anything else is
    /// compared against zero, C-style.
    pub fn to_uppaal_bool(&self, args: &HashMap<&str, String>) -> String {
        if let Term::Ternary { cond, then, els } = self {
            let is_one = |t: &Term| matches!(t, Term::Int(1) | Term::Bool(true));
            let is_zero = |t: &Term| matches!(t, Term::Int(0) | Term::Bool(false));
            if is_one(then) && is_zero(els) {
                return cond.to_uppaal(args);
            }
        }
        format!("({}) != 0", self.to_uppaal(args))
    }
}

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

/// The checked contract of one Pancake function.
#[derive(Debug, Clone)]
pub struct FnContract {
    /// Function name.
    pub name: String,
    /// Parameter names in declaration order.
    pub params: Vec<String>,
    /// Parsed `requires` clauses.
    pub requires: Vec<Term>,
    /// Parsed `ensures` clauses.
    pub ensures: Vec<Term>,
    /// Original clause texts, for traceability comments in the model.
    pub clause_texts: Vec<String>,
    /// `E` from the unique `ensures retval == E`, over parameters and
    /// constants. `None` when the function's return value is unconstrained
    /// or only constrained non-deterministically (a range, a disjunction).
    pub summary: Option<Term>,
    /// Why calling the function has a side effect, from the reader; `None`
    /// when none was found.
    pub impurity: Option<String>,
}

impl FnContract {
    /// Build and check the contract of a foreign function from its
    /// `requires`/`ensures` annotations; any other annotation is the
    /// verifier's and is not read. `consts` are the `.fis` constants a
    /// clause may name besides the parameters.
    ///
    /// # Errors
    ///
    /// A clause outside the subset; an identifier that is neither a
    /// parameter nor a constant (Pancake globals and the heap are not
    /// modelled); `retval` in a `requires`; or two `retval == …` clauses.
    pub fn from_foreign(func: &ForeignFn, consts: &[&str]) -> Result<Self> {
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
                if t.mentions_retval() {
                    bail!(
                        "function `{}`: `requires {}` mentions `retval`, which only exists after the call",
                        func.name,
                        rest.trim()
                    );
                }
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

        let mut summary = None;
        for clause in &ensures {
            let Some(rhs) = deterministic_rhs(clause) else {
                continue;
            };
            if summary.is_some() {
                bail!(
                    "function `{}`: two `ensures retval == …` clauses; fic needs exactly one \
                     deterministic summary of the return value",
                    func.name
                );
            }
            summary = Some(rhs.clone());
        }

        Ok(FnContract {
            name: func.name.clone(),
            params,
            requires,
            ensures,
            clause_texts,
            summary,
            impurity: func.impurity.clone(),
        })
    }

    /// Bind call-site argument texts to parameters, checking arity.
    pub fn bind<'a>(&'a self, args: &[String]) -> Result<HashMap<&'a str, String>> {
        if args.len() != self.params.len() {
            bail!(
                "`{}` takes {} argument(s) but is called with {}",
                self.name,
                self.params.len(),
                args.len()
            );
        }
        Ok(self
            .params
            .iter()
            .map(String::as_str)
            .zip(args.iter().cloned())
            .collect())
    }
}

/// `retval == E` or `E == retval` with `E` free of `retval` → `E`.
fn deterministic_rhs(clause: &Term) -> Option<&Term> {
    let Term::Binary {
        op: BinOp::Eq,
        lhs,
        rhs,
    } = clause
    else {
        return None;
    };
    match (lhs.as_ref(), rhs.as_ref()) {
        (Term::RetVal, e) | (e, Term::RetVal) if !e.mentions_retval() => Some(e),
        _ => None,
    }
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

    fn no_args() -> HashMap<&'static str, String> {
        HashMap::new()
    }

    #[test]
    fn precedence_and_rendering() {
        let t = parse_term("1 + 2 * 3").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "(1) + ((2) * (3))");
        let t = parse_term("0 <= r && r < 5").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "((0) <= (r)) && ((r) < (5))");
        let t = parse_term("a - b - c").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "((a) - (b)) - (c)");
        let t = parse_term("!(x == 1) || y >= 2").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "(!((x) == (1))) || ((y) >= (2))");
        let t = parse_term("-x + 0x10").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "(-(x)) + (16)");
        let t = parse_term(" old(r) + 1 ").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "(r) + (1)");
        let t = parse_term("c ? true : false").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "(c) ? (true) : (false)");
    }

    #[test]
    fn multiline_clause_parses() {
        let t = parse_term("0 <= r &&\n     r < 10").unwrap();
        assert_eq!(t.to_uppaal(&no_args()), "((0) <= (r)) && ((r) < (10))");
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
    fn summary_is_the_unique_retval_equation() {
        let c = FnContract::from_foreign(
            &func("tally", &["r"], &["0 <= r && r < 5"], &["retval == r + 1"]),
            &[],
        )
        .unwrap();
        let args = c.bind(&["rounds".to_string()]).unwrap();
        assert_eq!(
            c.summary.as_ref().unwrap().to_uppaal(&args),
            "(rounds) + (1)"
        );
        assert_eq!(
            c.clause_texts,
            vec!["requires 0 <= r && r < 5", "ensures retval == r + 1"]
        );

        // Flipped equation and old() are fine.
        let c = FnContract::from_foreign(&func("f", &["r"], &[], &["old(r) * 2 == retval"]), &[])
            .unwrap();
        assert_eq!(c.summary.unwrap().to_uppaal(&no_args()), "(r) * (2)");

        // A range alone gives no summary.
        let c = FnContract::from_foreign(
            &func("poll", &[], &[], &["0 <= retval && retval <= 1"]),
            &[],
        )
        .unwrap();
        assert!(c.summary.is_none());

        // Two equations are ambiguous.
        let err = FnContract::from_foreign(
            &func("f", &["r"], &[], &["retval == r", "retval == r + 0"]),
            &[],
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("two `ensures retval == …`"), "{err}");
    }

    #[test]
    fn guard_rendering_simplifies_word_booleans() {
        let c = FnContract::from_foreign(
            &func(
                "keep_playing",
                &["r"],
                &["0 <= r"],
                &["retval == (r < 5 ? 1 : 0)"],
            ),
            &[],
        )
        .unwrap();
        let args = c.bind(&["rounds".to_string()]).unwrap();
        let summary = c.summary.as_ref().unwrap();
        assert_eq!(summary.to_uppaal_bool(&args), "(rounds) < (5)");
        assert_eq!(summary.to_uppaal(&args), "((rounds) < (5)) ? (1) : (0)");

        let c =
            FnContract::from_foreign(&func("f", &["r"], &[], &["retval == r + 1"]), &[]).unwrap();
        let args = c.bind(&["x".to_string()]).unwrap();
        assert_eq!(
            c.summary.as_ref().unwrap().to_uppaal_bool(&args),
            "((x) + (1)) != 0"
        );
    }

    #[test]
    fn identifiers_must_be_parameters_and_retval_only_in_ensures() {
        let err = FnContract::from_foreign(&func("f", &["r"], &[], &["retval == r + g"]), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("`g`, which is neither a parameter"), "{err}");
        let err = FnContract::from_foreign(&func("f", &["r"], &["retval > 0"], &[]), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("mentions `retval`"), "{err}");
    }

    #[test]
    fn arity_is_checked_at_bind() {
        let c = FnContract::from_foreign(&func("f", &["a", "b"], &[], &["retval == a + b"]), &[])
            .unwrap();
        assert!(c.bind(&["1".to_string()]).is_err());
        let args = c.bind(&["(x) + (1)".to_string(), "y".to_string()]).unwrap();
        assert_eq!(
            c.summary.as_ref().unwrap().to_uppaal(&args),
            "((x) + (1)) + (y)"
        );
    }
}
