//! The contract IR — what an imported function's annotations say, in a form
//! independent of the language they were written in.
//!
//! A verifier annotation is written in its verifier's assertion language:
//! Viper for a `.pnk` file, ACSL for a `.c` one. Once parsed, fic keeps the
//! same thing either way — a [`Term`] over parameters, constants and
//! `retval`, a [`FnContract`] per function, and a [`ContractTable`] keyed by
//! `(pd, alias, function)`. The per-language readers produce these; rendering
//! them as UPPAAL syntax is `uppaal::contract`'s business, and this module
//! has no printer.
//!
//! This is contract *extraction*, not summarisation: fic trusts and
//! mechanically translates what an annotation states, deriving nothing by
//! its own analysis (#149).

use std::collections::HashMap;

use anyhow::{bail, Result};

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
    /// Original clause texts, for traceability comments in the model.
    pub clause_texts: Vec<String>,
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
        clause_texts: Vec<String>,
        impurity: Option<String>,
    ) -> Result<Self> {
        if let Some(i) = requires.iter().position(Term::mentions_retval) {
            bail!(
                "function `{name}`: `{}` mentions the return value, which only exists after the call",
                clause_texts.get(i).map_or("requires …", String::as_str)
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
            clause_texts,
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

/// Contracts of every foreign function callable from a project, keyed by
/// protection domain and import alias. Empty when no PD imports an
/// annotated file.
#[derive(Debug, Default)]
pub struct ContractTable {
    pds: HashMap<String, PdContracts>,
}

/// One PD's annotated imports: alias → function name → contract.
#[derive(Debug, Default)]
pub struct PdContracts {
    aliases: HashMap<String, HashMap<String, FnContract>>,
}

impl PdContracts {
    /// The contracts read for one import alias.
    pub fn insert_alias(&mut self, alias: String, functions: HashMap<String, FnContract>) {
        self.aliases.insert(alias, functions);
    }

    /// `true` when the alias is one of this PD's annotated imports.
    pub fn has_alias(&self, alias: &str) -> bool {
        self.aliases.contains_key(alias)
    }

    /// The contract of `alias.fn_name`, if there is one.
    pub fn contract(&self, alias: &str, fn_name: &str) -> Option<&FnContract> {
        self.aliases.get(alias)?.get(fn_name)
    }
}

impl ContractTable {
    /// Record one reader's contracts for `pd`. A PD can import a `.pnk` and
    /// a `.c`, so a second call for the same PD adds its aliases to the
    /// first; an alias belongs to one import, so nothing conflicts.
    pub fn insert_pd(&mut self, pd: String, contracts: PdContracts) {
        self.pds
            .entry(pd)
            .or_default()
            .aliases
            .extend(contracts.aliases);
    }

    /// `true` when `alias` names an annotated import of `pd`.
    pub fn is_contracted_alias(&self, pd: &str, alias: &str) -> bool {
        self.pds.get(pd).is_some_and(|p| p.has_alias(alias))
    }

    /// The contract of `alias.fn_name` in `pd`, if there is one.
    pub fn contract(&self, pd: &str, alias: &str, fn_name: &str) -> Option<&FnContract> {
        self.pds.get(pd)?.contract(alias, fn_name)
    }

    /// `true` when no PD has contracts.
    pub fn is_empty(&self) -> bool {
        self.pds.is_empty()
    }

    /// Number of contracted functions across all PDs and aliases.
    pub fn function_count(&self) -> usize {
        self.pds
            .values()
            .flat_map(|p| p.aliases.values())
            .map(HashMap::len)
            .sum()
    }

    /// The same count per language, in a fixed order.
    pub fn function_counts(&self) -> Vec<(ForeignLang, usize)> {
        let mut counts: Vec<(ForeignLang, usize)> = Vec::new();
        for c in self
            .pds
            .values()
            .flat_map(|p| p.aliases.values())
            .flat_map(HashMap::values)
        {
            match counts.iter_mut().find(|(l, _)| *l == c.lang) {
                Some((_, n)) => *n += 1,
                None => counts.push((c.lang, 1)),
            }
        }
        counts.sort_by_key(|(l, _)| l.to_string());
        counts
    }

    /// Every `(alias, contract)` pair `pd` imports, sorted by `(alias,
    /// name)` so the declared functions come out in one order.
    pub fn functions(&self, pd: &str) -> Vec<(&str, &FnContract)> {
        let Some(p) = self.pds.get(pd) else {
            return Vec::new();
        };
        let mut out: Vec<(&str, &FnContract)> = p
            .aliases
            .iter()
            .flat_map(|(alias, fns)| fns.values().map(move |c| (alias.as_str(), c)))
            .collect();
        out.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        out
    }
}

/// Every contract a project declares, whatever language wrote it.
///
/// One call per reader, merged into one table: the backend asks
/// `(pd, alias, function)` and does not care whether the answer came from a
/// `.pnk`'s Viper or a `.c`'s ACSL.
///
/// # Errors
///
/// Whatever either reader rejects: a clause outside fic's subset, an
/// identifier that is neither a parameter nor a `.fis` constant, or a
/// Pancake call site that fails its usage check.
pub fn build(table: &crate::symtab::SymbolTable<'_>) -> Result<ContractTable> {
    let mut out = crate::foreign::pnk::contracts(table)?;
    for (pd, contracts) in crate::foreign::c::contracts(table)?.pds {
        out.insert_pd(pd, contracts);
    }
    Ok(out)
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
            vec!["requires 0 <= r".into(), "ensures retval == r + 1".into()],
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
            vec!["ensures retval < 8".into()],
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
            Vec::new(),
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
            vec!["requires retval < 1".into()],
            None,
        )
        .expect_err("retval before the call");
        assert!(
            err.to_string().contains("only exists after the call"),
            "{err}"
        );
    }

    #[test]
    fn functions_come_out_in_a_deterministic_order() {
        let mut table = ContractTable::default();
        let mut pd = PdContracts::default();
        let contract = |name: &str| FnContract {
            lang: ForeignLang::Pancake,
            name: name.into(),
            params: Vec::new(),
            requires: Vec::new(),
            ensures: Vec::new(),
            clause_texts: Vec::new(),
            retval: None,
            impurity: None,
        };
        pd.insert_alias("z".into(), HashMap::from([("a".into(), contract("a"))]));
        pd.insert_alias(
            "io".into(),
            HashMap::from([("b".into(), contract("b")), ("a".into(), contract("a"))]),
        );
        table.insert_pd("ping".into(), pd);

        let names: Vec<(&str, &str)> = table
            .functions("ping")
            .iter()
            .map(|(alias, c)| (*alias, c.name.as_str()))
            .collect();
        assert_eq!(names, vec![("io", "a"), ("io", "b"), ("z", "a")]);
        assert!(table.is_contracted_alias("ping", "io"));
        assert_eq!(table.function_count(), 3);
    }
}
