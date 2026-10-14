//! The contract IR — what an imported function's annotations say, in a form
//! independent of the language they were written in.
//!
//! A verifier annotation is written in its verifier's assertion language:
//! Viper for a `.pnk` file, ACSL for a `.c` one. Once parsed, fic keeps the
//! same thing either way — a [`Term`] over parameters, constants and
//! `retval`, a [`FnContract`] per function, and a [`ContractTable`] keyed by
//! the foreign function, however many programs import its file. The per-language readers produce these; rendering
//! them as UPPAAL syntax is `xta_backend::contract`'s business, and this module
//! has no printer.
//!
//! This is contract *extraction*, not summarisation: fic trusts and
//! mechanically translates what an annotation states, deriving nothing by
//! its own analysis (#149).

use std::collections::HashMap;

use anyhow::{bail, Result};

use crate::foreign::ForeignLang;
use crate::rast::ForeignFnRef;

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
            Term::Old(t) | Term::Unary { operand: t, .. } => (Some(&**t), None, None),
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
        })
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

/// The contract of each foreign function a project imports that has one.
/// Empty when no imported file is annotated.
#[derive(Debug, Default)]
pub struct ContractTable {
    fns: HashMap<ForeignFnRef, FnContract>,
}

impl ContractTable {
    /// Record `f`'s contract.
    pub fn insert(&mut self, f: ForeignFnRef, contract: FnContract) {
        self.fns.insert(f, contract);
    }

    /// The contract of `f`, if it has one.
    pub fn contract(&self, f: ForeignFnRef) -> Option<&FnContract> {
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
        use crate::rast::{Idx, ModuleId};

        let contract = |lang, name: &str| FnContract {
            lang,
            name: name.into(),
            params: Vec::new(),
            requires: Vec::new(),
            ensures: Vec::new(),
            retval: None,
            impurity: None,
        };
        let f = |module, index| ForeignFnRef {
            module: ModuleId::new(module),
            index,
        };
        let mut table = ContractTable::default();
        table.insert(f(0, 1), contract(ForeignLang::Pancake, "b"));
        table.insert(f(1, 0), contract(ForeignLang::C, "a"));
        assert_eq!(table.contract(f(0, 1)).map(|c| c.name.as_str()), Some("b"));
        assert!(table.contract(f(0, 0)).is_none());
        assert_eq!(table.function_count(), 2);
        assert_eq!(
            table.function_counts(),
            vec![(ForeignLang::C, 1), (ForeignLang::Pancake, 1)]
        );
    }
}
