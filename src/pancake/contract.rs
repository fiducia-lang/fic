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
//! clause (or `E == retval`), with `E` over parameters only. At a call site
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

use super::explore::PancakeFn;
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
    /// `gv.<field>`: a ghost field of the shared-memory model — the abstract
    /// value of a shared cell, which the Viper model's `store_*`/`load_*`
    /// contracts keep in step with the real word. The model mirrors each
    /// ghost field as a UPPAAL global of the same name, so an
    /// `ensures gv.f == E` is an update and an `ensures retval == gv.f` a
    /// read. `old(gv.f)` is the value before the call — the current one, in
    /// an update.
    Ghost(String),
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
            Term::Int(_) | Term::Bool(_) | Term::Param(_) | Term::Ghost(_) => false,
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
            Term::Int(_) | Term::Bool(_) | Term::RetVal | Term::Ghost(_) => {}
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
            Term::Ghost(field) => field.clone(),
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
            preceded(("gv", ws, '.', ws), identifier).map(|f: &str| Term::Ghost(f.to_string())),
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
    /// `E` from the unique `ensures retval == E`, over parameters only.
    /// `None` when the function's return value is unconstrained or only
    /// constrained non-deterministically (a range, a disjunction).
    pub summary: Option<Term>,
    /// When there is no deterministic summary: the finite set or range of
    /// return values the `ensures` clauses admit, if they pin one down.
    /// The model treats such a call as the environment's choice (a UPPAAL
    /// `select`). `None` when `retval` is unconstrained or the constraint is
    /// outside the recognised shapes.
    pub nondet: Option<Nondet>,
    /// Updates to shared-memory ghost fields, one per `ensures gv.f == E`
    /// clause (`E` free of `retval`), in clause order with the clause text:
    /// the call's effect on the shared state the model mirrors as globals.
    pub effects: Vec<GhostEffect>,
}

/// One `ensures gv.<field> == E` clause: after the call the ghost field
/// holds `E`, evaluated over the call's arguments and the pre-call ghost
/// state.
#[derive(Debug, Clone)]
pub struct GhostEffect {
    /// The ghost field written.
    pub field: String,
    /// Its new value.
    pub value: Term,
    /// The clause as written, for traceability.
    pub clause: String,
}

/// `true` for a clause that is only a permission (`acc(…)`): it says
/// nothing about values, so fic records it and moves on. A permission
/// conjoined with anything else is still rejected by [`parse_term`].
fn is_permission_clause(text: &str) -> bool {
    let t = text.trim();
    let Some(rest) = t.strip_prefix("acc(") else {
        return false;
    };
    let mut depth = 1usize;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return rest[i + 1..].trim().is_empty();
                }
            }
            _ => {}
        }
    }
    false
}

/// `gv.f == E` or `E == gv.f` with `E` free of `retval` → the effect on
/// `f`; frames (`gv.f == old(gv.f)`, `gv.f == gv.f`) are dropped.
fn ghost_effect(clause: &Term) -> Option<(&str, &Term)> {
    let Term::Binary {
        op: BinOp::Eq,
        lhs,
        rhs,
    } = clause
    else {
        return None;
    };
    let (field, value) = match (lhs.as_ref(), rhs.as_ref()) {
        (Term::Ghost(f), v) if !v.mentions_retval() => (f.as_str(), v),
        (v, Term::Ghost(f)) if !v.mentions_retval() && !matches!(v, Term::Ghost(_)) => {
            (f.as_str(), v)
        }
        _ => return None,
    };
    let is_frame = match value {
        Term::Ghost(g) => g == field,
        Term::Old(inner) => matches!(inner.as_ref(), Term::Ghost(g) if g == field),
        _ => false,
    };
    (!is_frame).then_some((field, value))
}

/// A non-deterministic summary of a return value: the values a function's
/// `ensures` clauses admit when none of them fixes `retval` to an
/// expression. `ensures retval == 1 || retval == 2` is `Range { lo: 1, hi: 2 }`
/// (contiguous sets normalise to ranges); `ensures retval == 1 || retval == 3`
/// is `Set([1, 3])`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nondet {
    /// A non-contiguous finite set, sorted and deduplicated.
    Set(Vec<i128>),
    /// Every value from `lo` to `hi` inclusive (`lo <= hi`).
    Range {
        /// Lowest admitted value.
        lo: i128,
        /// Highest admitted value.
        hi: i128,
    },
}

impl Nondet {
    /// Inclusive bounds, for a `select v : int[lo,hi]` label.
    pub fn bounds(&self) -> (i128, i128) {
        match self {
            Nondet::Set(values) => (values[0], values[values.len() - 1]),
            Nondet::Range { lo, hi } => (*lo, *hi),
        }
    }

    /// The guard that narrows a select variable ranging over [`Self::bounds`]
    /// to the admitted values; `None` when the bounds are already exact.
    pub fn select_guard(&self, var: &str) -> Option<String> {
        match self {
            Nondet::Range { .. } => None,
            Nondet::Set(values) => Some(format!(
                "({})",
                values
                    .iter()
                    .map(|v| format!("{var} == {v}"))
                    .collect::<Vec<_>>()
                    .join(" || ")
            )),
        }
    }
}

/// One conjunct of a constraint on `retval`.
enum Bound {
    Set(Vec<i128>),
    Lo(i128),
    Hi(i128),
}

/// `retval == a || retval == b || …` → the values, or `None` for any other shape.
fn retval_set(t: &Term) -> Option<Vec<i128>> {
    match t {
        Term::Binary {
            op: BinOp::Eq,
            lhs,
            rhs,
        } => match (lhs.as_ref(), rhs.as_ref()) {
            (Term::RetVal, Term::Int(v)) | (Term::Int(v), Term::RetVal) => Some(vec![*v]),
            _ => None,
        },
        Term::Binary {
            op: BinOp::Or,
            lhs,
            rhs,
        } => {
            let mut values = retval_set(lhs)?;
            values.extend(retval_set(rhs)?);
            Some(values)
        }
        _ => None,
    }
}

/// Decompose a clause into bounds on `retval`; `false` when any conjunct has
/// a shape fic does not recognise.
fn retval_bounds(t: &Term, out: &mut Vec<Bound>) -> bool {
    if let Some(values) = retval_set(t) {
        out.push(Bound::Set(values));
        return true;
    }
    let Term::Binary { op, lhs, rhs } = t else {
        return false;
    };
    match (op, lhs.as_ref(), rhs.as_ref()) {
        (BinOp::And, l, r) => retval_bounds(l, out) && retval_bounds(r, out),
        (BinOp::Le, Term::Int(lo), Term::RetVal) | (BinOp::Ge, Term::RetVal, Term::Int(lo)) => {
            out.push(Bound::Lo(*lo));
            true
        }
        (BinOp::Lt, Term::Int(lo), Term::RetVal) | (BinOp::Gt, Term::RetVal, Term::Int(lo)) => {
            out.push(Bound::Lo(lo + 1));
            true
        }
        (BinOp::Le, Term::RetVal, Term::Int(hi)) | (BinOp::Ge, Term::Int(hi), Term::RetVal) => {
            out.push(Bound::Hi(*hi));
            true
        }
        (BinOp::Lt, Term::RetVal, Term::Int(hi)) | (BinOp::Gt, Term::Int(hi), Term::RetVal) => {
            out.push(Bound::Hi(hi - 1));
            true
        }
        _ => false,
    }
}

/// The finite set or range of return values admitted by the `retval`
/// clauses together, or `None` if any clause is outside the recognised
/// shapes or the result is unbounded or empty.
fn nondet_summary(clauses: &[&Term]) -> Option<Nondet> {
    let mut bounds = Vec::new();
    for clause in clauses {
        if !retval_bounds(clause, &mut bounds) {
            return None;
        }
    }
    let mut lo: Option<i128> = None;
    let mut hi: Option<i128> = None;
    let mut set: Option<Vec<i128>> = None;
    for bound in bounds {
        match bound {
            Bound::Lo(v) => lo = Some(lo.map_or(v, |l: i128| l.max(v))),
            Bound::Hi(v) => hi = Some(hi.map_or(v, |h: i128| h.min(v))),
            Bound::Set(values) => {
                set = Some(match set {
                    None => values,
                    Some(prev) => prev.into_iter().filter(|v| values.contains(v)).collect(),
                });
            }
        }
    }
    let Some(values) = set else {
        // Bounds only: both must be present and consistent.
        let (l, h) = (lo?, hi?);
        return (l <= h).then_some(Nondet::Range { lo: l, hi: h });
    };
    let mut values: Vec<i128> = values
        .into_iter()
        .filter(|v| lo.is_none_or(|l| *v >= l) && hi.is_none_or(|h| *v <= h))
        .collect();
    values.sort_unstable();
    values.dedup();
    let (first, last) = (*values.first()?, *values.last()?);
    let contiguous = last - first + 1 == values.len() as i128;
    Some(if contiguous {
        Nondet::Range {
            lo: first,
            hi: last,
        }
    } else {
        Nondet::Set(values)
    })
}

impl FnContract {
    /// Build and check the contract of a decoded function.
    ///
    /// # Errors
    ///
    /// A clause outside the subset; an identifier that is not a parameter
    /// (Pancake globals and the heap are not modelled); `retval` in a
    /// `requires`; or two `retval == …` clauses.
    pub fn from_function(func: &PancakeFn) -> Result<Self> {
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        let mut clause_texts = Vec::new();

        for text in &func.requires {
            if is_permission_clause(text) {
                clause_texts.push(format!("requires {}", text.trim()));
                continue;
            }
            let t = parse_term(text).map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
            if t.mentions_retval() {
                bail!(
                    "function `{}`: `requires {}` mentions `retval`, which only exists after the call",
                    func.name,
                    text.trim()
                );
            }
            check_identifiers(&func.name, text, &t, &func.params)?;
            clause_texts.push(format!("requires {}", text.trim()));
            requires.push(t);
        }
        let mut effects: Vec<GhostEffect> = Vec::new();
        for text in &func.ensures {
            if is_permission_clause(text) {
                clause_texts.push(format!("ensures {}", text.trim()));
                continue;
            }
            let t = parse_term(text).map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
            check_identifiers(&func.name, text, &t, &func.params)?;
            let clause = format!("ensures {}", text.trim());
            if let Some((field, value)) = ghost_effect(&t) {
                if effects.iter().any(|e| e.field == field) {
                    bail!(
                        "function `{}`: two `ensures gv.{field} == …` clauses; fic needs one \
                         value per ghost field",
                        func.name
                    );
                }
                effects.push(GhostEffect {
                    field: field.to_string(),
                    value: value.clone(),
                    clause: clause.clone(),
                });
            }
            clause_texts.push(clause);
            ensures.push(t);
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

        // No deterministic summary: do the `retval` clauses at least bound
        // the value to a finite set? That is the environment's choice, and
        // the model can enumerate it.
        let nondet = if summary.is_some() {
            None
        } else {
            let retval_clauses: Vec<&Term> =
                ensures.iter().filter(|t| t.mentions_retval()).collect();
            if retval_clauses.is_empty() {
                None
            } else {
                nondet_summary(&retval_clauses)
            }
        };

        Ok(FnContract {
            name: func.name.clone(),
            params: func.params.clone(),
            requires,
            ensures,
            clause_texts,
            summary,
            nondet,
            effects,
        })
    }

    /// Every ghost field the contract mentions, in first-occurrence order.
    pub fn ghost_fields(&self) -> Vec<&str> {
        fn walk<'a>(t: &'a Term, out: &mut Vec<&'a str>) {
            match t {
                Term::Ghost(f) => {
                    if !out.contains(&f.as_str()) {
                        out.push(f);
                    }
                }
                Term::Int(_) | Term::Bool(_) | Term::Param(_) | Term::RetVal => {}
                Term::Old(t) | Term::Unary { operand: t, .. } => walk(t, out),
                Term::Binary { lhs, rhs, .. } => {
                    walk(lhs, out);
                    walk(rhs, out);
                }
                Term::Ternary { cond, then, els } => {
                    walk(cond, out);
                    walk(then, out);
                    walk(els, out);
                }
            }
        }
        let mut out: Vec<&str> = Vec::new();
        for t in self.requires.iter().chain(self.ensures.iter()) {
            walk(t, &mut out);
        }
        out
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

fn check_identifiers(fn_name: &str, text: &str, t: &Term, params: &[String]) -> Result<()> {
    for id in t.identifiers() {
        if !params.iter().any(|p| p == id) {
            bail!(
                "function `{fn_name}`: clause `{}` refers to `{id}`, which is not a parameter \
                 (Pancake globals and the heap are outside fic's contract subset)",
                text.trim()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn func(name: &str, params: &[&str], requires: &[&str], ensures: &[&str]) -> PancakeFn {
        PancakeFn {
            name: name.to_string(),
            params: params.iter().map(|s| s.to_string()).collect(),
            requires: requires.iter().map(|s| s.to_string()).collect(),
            ensures: ensures.iter().map(|s| s.to_string()).collect(),
            impurity: None,
            callees: Vec::new(),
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
        let c = FnContract::from_function(&func(
            "tally",
            &["r"],
            &["0 <= r && r < 5"],
            &["retval == r + 1"],
        ))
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
        let c =
            FnContract::from_function(&func("f", &["r"], &[], &["old(r) * 2 == retval"])).unwrap();
        assert_eq!(c.summary.unwrap().to_uppaal(&no_args()), "(r) * (2)");

        // A range alone gives no deterministic summary, but a bounded
        // non-deterministic one.
        let c = FnContract::from_function(&func("poll", &[], &[], &["0 <= retval && retval <= 1"]))
            .unwrap();
        assert!(c.summary.is_none());
        assert_eq!(c.nondet, Some(Nondet::Range { lo: 0, hi: 1 }));

        // Two equations are ambiguous.
        let err =
            FnContract::from_function(&func("f", &["r"], &[], &["retval == r", "retval == r + 0"]))
                .unwrap_err()
                .to_string();
        assert!(err.contains("two `ensures retval == …`"), "{err}");
    }

    #[test]
    fn nondeterministic_summaries_are_finite_sets_or_ranges() {
        let nondet = |ensures: &[&str]| {
            FnContract::from_function(&func("f", &["x"], &[], ensures))
                .unwrap()
                .nondet
        };
        // Disjunctions of equalities: a set, normalised to a range when contiguous.
        assert_eq!(
            nondet(&["retval == 1 || retval == 2"]),
            Some(Nondet::Range { lo: 1, hi: 2 })
        );
        assert_eq!(
            nondet(&["retval == 3 || retval == 1"]),
            Some(Nondet::Set(vec![1, 3]))
        );
        // A single equality is a deterministic summary, not a choice.
        let c = FnContract::from_function(&func("f", &["x"], &[], &["retval == 7"])).unwrap();
        assert_eq!(c.summary, Some(Term::Int(7)));
        assert!(c.nondet.is_none());
        // Bounds, strict and non-strict, across clauses, both operand orders.
        assert_eq!(
            nondet(&["0 <= retval", "retval < 4"]),
            Some(Nondet::Range { lo: 0, hi: 3 })
        );
        assert_eq!(
            nondet(&["retval >= 2 && 5 >= retval"]),
            Some(Nondet::Range { lo: 2, hi: 5 })
        );
        // A set narrowed by a bound.
        assert_eq!(
            nondet(&["retval == 1 || retval == 2 || retval == 9", "retval < 5"]),
            Some(Nondet::Range { lo: 1, hi: 2 })
        );
        // Unbounded, empty, or an unrecognised shape: no summary at all.
        assert_eq!(nondet(&["retval >= 0"]), None);
        assert_eq!(nondet(&["retval >= 5 && retval <= 2"]), None);
        assert_eq!(nondet(&["retval == x + 1 || retval == 0"]), None);
        assert_eq!(nondet(&["retval != 3"]), None);
        // A deterministic summary wins; nothing non-deterministic alongside.
        let c = FnContract::from_function(&func("f", &["x"], &[], &["retval == x + 1"])).unwrap();
        assert!(c.summary.is_some() && c.nondet.is_none());

        let set = Nondet::Set(vec![1, 3]);
        assert_eq!(set.bounds(), (1, 3));
        assert_eq!(set.select_guard("s").as_deref(), Some("(s == 1 || s == 3)"));
        assert_eq!(Nondet::Range { lo: 1, hi: 2 }.select_guard("s"), None);
    }

    #[test]
    fn ghost_fields_give_effects_and_deterministic_reads() {
        // The shape Silicon proves against a shared-memory model (ivpump.vpr).
        let w = FnContract::from_function(&func(
            "write_command",
            &["k"],
            &["acc(gv.cmd_val)", "k == 1 || k == 2"],
            &["acc(gv.cmd_val)", "gv.cmd_val == k"],
        ))
        .unwrap();
        assert!(w.summary.is_none() && w.nondet.is_none());
        assert_eq!(w.effects.len(), 1);
        assert_eq!(w.effects[0].field, "cmd_val");
        let args = w.bind(&["key".to_string()]).unwrap();
        assert_eq!(w.effects[0].value.to_uppaal(&args), "key");
        assert_eq!(w.effects[0].clause, "ensures gv.cmd_val == k");
        // Permission clauses are kept for traceability, not parsed.
        assert_eq!(w.clause_texts[0], "requires acc(gv.cmd_val)");
        assert_eq!(w.ghost_fields(), vec!["cmd_val"]);

        let r = FnContract::from_function(&func(
            "read_command",
            &[],
            &["acc(gv.cmd_val, 1/2)"],
            &["acc(gv.cmd_val, 1/2)", "retval == gv.cmd_val"],
        ))
        .unwrap();
        assert_eq!(r.summary.as_ref().unwrap().to_uppaal(&no_args()), "cmd_val");
        assert!(r.effects.is_empty());

        // A counter: the new value over the old.
        let c =
            FnContract::from_function(&func("bump", &[], &[], &["gv.n == old(gv.n) + 1"])).unwrap();
        assert_eq!(c.effects[0].value.to_uppaal(&no_args()), "(n) + (1)");
        // Frames are not effects.
        let f = FnContract::from_function(&func("f", &[], &[], &["gv.n == old(gv.n)"])).unwrap();
        assert!(f.effects.is_empty());
        // Two values for one field are rejected; a permission conjoined with
        // a value is still outside the subset.
        let err = FnContract::from_function(&func("f", &[], &[], &["gv.n == 1", "gv.n == 2"]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("two `ensures gv.n == …`"), "{err}");
        assert!(
            FnContract::from_function(&func("f", &["x"], &["acc(gv.n) && x > 0"], &[])).is_err()
        );
        // `gv` alone is an ordinary identifier.
        assert!(parse_term("gv + 1").is_ok());
    }

    #[test]
    fn guard_rendering_simplifies_word_booleans() {
        let c = FnContract::from_function(&func(
            "keep_playing",
            &["r"],
            &["0 <= r"],
            &["retval == (r < 5 ? 1 : 0)"],
        ))
        .unwrap();
        let args = c.bind(&["rounds".to_string()]).unwrap();
        let summary = c.summary.as_ref().unwrap();
        assert_eq!(summary.to_uppaal_bool(&args), "(rounds) < (5)");
        assert_eq!(summary.to_uppaal(&args), "((rounds) < (5)) ? (1) : (0)");

        let c = FnContract::from_function(&func("f", &["r"], &[], &["retval == r + 1"])).unwrap();
        let args = c.bind(&["x".to_string()]).unwrap();
        assert_eq!(
            c.summary.as_ref().unwrap().to_uppaal_bool(&args),
            "((x) + (1)) != 0"
        );
    }

    #[test]
    fn identifiers_must_be_parameters_and_retval_only_in_ensures() {
        let err = FnContract::from_function(&func("f", &["r"], &[], &["retval == r + g"]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("`g`, which is not a parameter"), "{err}");
        let err = FnContract::from_function(&func("f", &["r"], &["retval > 0"], &[]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("mentions `retval`"), "{err}");
    }

    #[test]
    fn arity_is_checked_at_bind() {
        let c =
            FnContract::from_function(&func("f", &["a", "b"], &[], &["retval == a + b"])).unwrap();
        assert!(c.bind(&["1".to_string()]).is_err());
        let args = c.bind(&["(x) + (1)".to_string(), "y".to_string()]).unwrap();
        assert_eq!(
            c.summary.as_ref().unwrap().to_uppaal(&args),
            "((x) + (1)) + (y)"
        );
    }
}
