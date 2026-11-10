//! The contract IR: an imported function's annotations, whichever language
//! they were written in (Viper for `.pnk`, ACSL for `.c`). A [`Term`] over
//! parameters, constants and `retval`, a [`FnContract`] per function, and a
//! [`ContractTable`] keyed by the foreign function. The readers produce it;
//! `xta_backend::contract` renders it.
//!
//! Extraction, not summarisation: fic translates what an annotation states
//! and derives nothing itself.

use std::collections::HashMap;

use anyhow::{bail, Result};

use crate::base::FfnId;
use crate::foreign::ForeignLang;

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
    /// The operator's spelling.
    pub fn symbol(self) -> &'static str {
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

    /// The operator a spelling denotes.
    ///
    /// # Panics
    ///
    /// On a spelling outside the subset; callers are parsers whose
    /// alternatives are exactly these.
    pub fn from_symbol(s: &str) -> Self {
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
    /// The function's return value (`retval` in Viper, `\result` in ACSL).
    RetVal,
    /// `base.name`: a field of the return value (`\result.origin`).
    Field {
        /// The struct value.
        base: Box<Term>,
        /// The field's name.
        name: String,
    },
    /// `old(t)`: the value at entry. Parameters are immutable from the
    /// caller's point of view, so `old(p)` means `p`.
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
    /// `lhs op rhs`, with the operator given by its spelling.
    pub fn binary(op: &str, lhs: Term, rhs: Term) -> Term {
        Term::Binary {
            op: BinOp::from_symbol(op),
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        }
    }

    /// The direct subterms.
    fn children(&self) -> impl Iterator<Item = &Term> {
        let (a, b, c) = match self {
            Term::Int(_) | Term::Bool(_) | Term::Param(_) | Term::RetVal => (None, None, None),
            Term::Old(t) | Term::Unary { operand: t, .. } | Term::Field { base: t, .. } => {
                (Some(&**t), None, None)
            }
            Term::Binary { lhs, rhs, .. } => (Some(&**lhs), Some(&**rhs), None),
            Term::Ternary { cond, then, els } => (Some(&**cond), Some(&**then), Some(&**els)),
        };
        [a, b, c].into_iter().flatten()
    }

    /// `true` if the term mentions the return value.
    pub fn mentions_retval(&self) -> bool {
        matches!(self, Term::RetVal) || self.children().any(Term::mentions_retval)
    }

    /// Every identifier the term mentions, in first-occurrence order.
    pub fn identifiers(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_identifiers(&mut out);
        out
    }

    fn collect_identifiers<'a>(&'a self, out: &mut Vec<&'a str>) {
        if let Term::Param(name) = self {
            if !out.contains(&name.as_str()) {
                out.push(name);
            }
        }
        for child in self.children() {
            child.collect_identifiers(out);
        }
    }
}

/// The checked contract of one foreign function.
#[derive(Debug, Clone)]
pub struct FnContract {
    /// The language the contract was written in.
    pub lang: ForeignLang,
    /// Function name.
    pub name: String,
    /// Parameter names in declaration order.
    pub params: Vec<String>,
    /// Parsed `requires` clauses.
    pub requires: Vec<Term>,
    /// Parsed `ensures` clauses.
    pub ensures: Vec<Term>,
    /// `E` from the unique `ensures retval == E`, over parameters and
    /// constants. `None` when the function's return value is unconstrained
    /// or only constrained non-deterministically (a range, a disjunction).
    pub retval: Option<Term>,
    /// Why calling the function has a side effect, from the reader; `None`
    /// when none was found.
    pub impurity: Option<String>,
    /// Each field of a struct result fixed by an `ensures \result.f == E`,
    /// `E` free of the result, in clause order.
    pub fields: Vec<(String, Term)>,
}

impl FnContract {
    /// Assemble a contract from clauses a reader has parsed, deriving its
    /// deterministic return value: the `E` of a unique `retval == E` with
    /// `E` free of `retval`.
    ///
    /// # Errors
    ///
    /// A `requires` that mentions the return value, which only exists after
    /// the call; or two `ensures retval == …` clauses.
    pub fn from_clauses(
        lang: ForeignLang,
        name: String,
        params: Vec<String>,
        requires: Vec<Term>,
        ensures: Vec<Term>,
        impurity: Option<String>,
    ) -> Result<Self> {
        if requires.iter().any(Term::mentions_retval) {
            bail!(
                "function `{name}`: a `requires` clause mentions the return value, which only \
                 exists after the call"
            );
        }

        let fields = ensures.iter().filter_map(field_value).collect();
        let mut retval = None;
        for clause in &ensures {
            let Some(rhs) = deterministic_rhs(clause) else {
                continue;
            };
            if retval.is_some() {
                bail!(
                    "function `{name}`: two `ensures retval == …` clauses; fic needs exactly one \
                     deterministic value for the return"
                );
            }
            retval = Some(rhs.clone());
        }

        Ok(FnContract {
            lang,
            name,
            params,
            requires,
            ensures,
            retval,
            impurity,
            fields,
        })
    }
}

/// `\result.f == E` or `E == \result.f`, `E` free of the result → `(f, E)`.
fn field_value(clause: &Term) -> Option<(String, Term)> {
    let Term::Binary {
        op: BinOp::Eq,
        lhs,
        rhs,
    } = clause
    else {
        return None;
    };
    let (field, e) = match (lhs.as_ref(), rhs.as_ref()) {
        (f @ Term::Field { .. }, e) | (e, f @ Term::Field { .. }) => (f, e),
        _ => return None,
    };
    let Term::Field { base, name } = field else {
        return None;
    };
    (**base == Term::RetVal && !e.mentions_retval()).then(|| (name.clone(), e.clone()))
}

impl FnContract {
    /// The interval the `ensures` bound the return value to, when they say
    /// only that: no `retval == E`, and every clause that mentions the
    /// return value compares it with constants under `&&` and `||`. `None`
    /// when unbounded, or when a clause says anything else.
    #[must_use]
    pub fn result_range(&self) -> Option<(i128, i128)> {
        if self.retval.is_some() {
            return None;
        }
        let mut range = (None, None);
        let mut bounded = false;
        for clause in self.ensures.iter().filter(|c| c.mentions_retval()) {
            range = meet(range, interval(clause)?);
            bounded = true;
        }
        match range {
            (Some(lo), Some(hi)) if bounded && lo <= hi => Some((lo, hi)),
            _ => None,
        }
    }
}

/// An interval's bounds, `None` unbounded.
type Interval = (Option<i128>, Option<i128>);

fn meet(a: Interval, b: Interval) -> Interval {
    let lo = match (a.0, b.0) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    };
    let hi = match (a.1, b.1) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    };
    (lo, hi)
}

/// The smallest interval holding both.
fn hull(a: Interval, b: Interval) -> Interval {
    let lo = a.0.zip(b.0).map(|(x, y)| x.min(y));
    let hi = a.1.zip(b.1).map(|(x, y)| x.max(y));
    (lo, hi)
}

/// The values of the return value `clause` allows, if it constrains only
/// the return value, against constants.
fn interval(clause: &Term) -> Option<Interval> {
    let Term::Binary { op, lhs, rhs } = clause else {
        return None;
    };
    match op {
        BinOp::And => Some(meet(interval(lhs)?, interval(rhs)?)),
        BinOp::Or => Some(hull(interval(lhs)?, interval(rhs)?)),
        BinOp::Eq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            // `retval op c`, or `c op retval` read the other way round.
            let (op, c) = match (lhs.as_ref(), rhs.as_ref()) {
                (Term::RetVal, c) => (*op, constant(c)?),
                (c, Term::RetVal) => (flipped(*op), constant(c)?),
                _ => return None,
            };
            Some(match op {
                BinOp::Eq => (Some(c), Some(c)),
                BinOp::Lt => (None, Some(c - 1)),
                BinOp::Le => (None, Some(c)),
                BinOp::Gt => (Some(c + 1), None),
                _ => (Some(c), None),
            })
        }
        _ => None,
    }
}

/// `c op x` as `x op' c`.
fn flipped(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        op => op,
    }
}

/// An integer literal, negated or not.
fn constant(t: &Term) -> Option<i128> {
    match t {
        Term::Int(n) => Some(*n),
        Term::Unary {
            op: UnaryOp::Neg,
            operand,
        } => constant(operand).map(|n| -n),
        _ => None,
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

/// The contract of each foreign function a program calls that has one.
/// Empty when no called function is annotated.
#[derive(Debug, Default)]
pub struct ContractTable {
    fns: HashMap<FfnId, FnContract>,
}

impl ContractTable {
    /// Record `f`'s contract.
    pub fn insert(&mut self, f: FfnId, contract: FnContract) {
        self.fns.insert(f, contract);
    }

    /// The contract of `f`, if it has one.
    pub fn contract(&self, f: FfnId) -> Option<&FnContract> {
        self.fns.get(&f)
    }

    /// `true` when no function has a contract.
    pub fn is_empty(&self) -> bool {
        self.fns.is_empty()
    }

    /// Number of contracted functions.
    pub fn function_count(&self) -> usize {
        self.fns.len()
    }

    /// The same count per language, in a fixed order.
    pub fn function_counts(&self) -> Vec<(ForeignLang, usize)> {
        let mut counts: Vec<(ForeignLang, usize)> = Vec::new();
        for c in self.fns.values() {
            match counts.iter_mut().find(|(l, _)| *l == c.lang) {
                Some((_, n)) => *n += 1,
                None => counts.push((c.lang, 1)),
            }
        }
        counts.sort_by_key(|(l, _)| l.to_string());
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retval_eq(e: Term) -> Term {
        Term::binary("==", Term::RetVal, e)
    }

    #[test]
    fn a_unique_retval_equality_is_the_deterministic_value() {
        let c = FnContract::from_clauses(
            ForeignLang::Pancake,
            "tally".into(),
            vec!["r".into()],
            vec![Term::binary("<=", Term::Int(0), Term::Param("r".into()))],
            vec![retval_eq(Term::binary(
                "+",
                Term::Param("r".into()),
                Term::Int(1),
            ))],
            None,
        )
        .expect("contract builds");
        assert_eq!(
            c.retval,
            Some(Term::binary("+", Term::Param("r".into()), Term::Int(1)))
        );
    }

    #[test]
    fn a_non_equality_ensures_leaves_the_return_free() {
        let c = FnContract::from_clauses(
            ForeignLang::Pancake,
            "pick".into(),
            Vec::new(),
            Vec::new(),
            vec![Term::binary("<", Term::RetVal, Term::Int(8))],
            None,
        )
        .expect("contract builds");
        assert!(c.retval.is_none());
    }

    fn ranged(ensures: Vec<Term>) -> Option<(i128, i128)> {
        FnContract::from_clauses(
            ForeignLang::C,
            "f".into(),
            Vec::new(),
            Vec::new(),
            ensures,
            None,
        )
        .expect("contract builds")
        .result_range()
    }

    #[test]
    fn a_bounded_return_has_its_interval() {
        let r = || Term::RetVal;
        let either = Term::binary(
            "||",
            Term::binary("==", r(), Term::Int(0)),
            Term::binary("==", r(), Term::Int(1)),
        );
        assert_eq!(ranged(vec![either]), Some((0, 1)));
        // `0 <= \result <= 3`, the constant on either side.
        let within = Term::binary(
            "&&",
            Term::binary("<=", Term::Int(0), r()),
            Term::binary("<=", r(), Term::Int(3)),
        );
        assert_eq!(ranged(vec![within]), Some((0, 3)));
        // Clauses meet; a strict bound is one in.
        let two = vec![
            Term::binary(">", r(), Term::Int(-1)),
            Term::binary("<", r(), Term::Int(4)),
        ];
        assert_eq!(ranged(two), Some((0, 3)));
    }

    #[test]
    fn an_unbounded_or_dependent_return_has_none() {
        assert_eq!(
            ranged(vec![Term::binary("<", Term::RetVal, Term::Int(8))]),
            None
        );
        let on_param = Term::binary("==", Term::RetVal, Term::Param("x".into()));
        assert_eq!(
            ranged(vec![
                Term::binary("<=", Term::Int(0), Term::RetVal),
                on_param
            ]),
            None
        );
        assert_eq!(ranged(vec![retval_eq(Term::Int(2))]), None, "deterministic");
    }

    #[test]
    fn a_result_field_fixed_by_ensures_is_collected() {
        let origin = || Term::Field {
            base: Box::new(Term::RetVal),
            name: "origin".into(),
        };
        let c = FnContract::from_clauses(
            ForeignLang::C,
            "eth_frame".into(),
            vec!["nth".into()],
            Vec::new(),
            vec![Term::binary("==", origin(), Term::Param("nth".into()))],
            None,
        )
        .expect("contract builds");
        assert_eq!(c.fields, [("origin".to_owned(), Term::Param("nth".into()))]);
        assert!(c.retval.is_none() && c.result_range().is_none());
    }

    #[test]
    fn two_retval_equalities_are_rejected() {
        let err = FnContract::from_clauses(
            ForeignLang::Pancake,
            "f".into(),
            Vec::new(),
            Vec::new(),
            vec![retval_eq(Term::Int(0)), retval_eq(Term::Int(1))],
            None,
        )
        .expect_err("two deterministic values");
        assert!(err.to_string().contains("two `ensures retval"), "{err}");
    }

    #[test]
    fn retval_in_a_precondition_is_rejected() {
        let err = FnContract::from_clauses(
            ForeignLang::Pancake,
            "f".into(),
            Vec::new(),
            vec![Term::binary("<", Term::RetVal, Term::Int(1))],
            Vec::new(),
            None,
        )
        .expect_err("retval before the call");
        assert!(
            err.to_string().contains("only exists after the call"),
            "{err}"
        );
    }

    #[test]
    fn a_contract_is_found_by_its_function() {
        use crate::base::Idx;

        let contract = |lang, name: &str| FnContract {
            lang,
            name: name.into(),
            params: Vec::new(),
            requires: Vec::new(),
            ensures: Vec::new(),
            retval: None,
            impurity: None,
            fields: Vec::new(),
        };
        let f = FfnId::new;
        let mut table = ContractTable::default();
        table.insert(f(1), contract(ForeignLang::Pancake, "b"));
        table.insert(f(2), contract(ForeignLang::C, "a"));
        assert_eq!(table.contract(f(1)).map(|c| c.name.as_str()), Some("b"));
        assert!(table.contract(f(0)).is_none());
        assert_eq!(table.function_count(), 2);
        assert_eq!(
            table.function_counts(),
            vec![(ForeignLang::C, 1), (ForeignLang::Pancake, 1)]
        );
    }
}
