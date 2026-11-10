//! Pancake contracts: pancake2viper's annotation IR, lifted to the contract IR.
//!
//! The `pancake2viper` crate parses each `/@ … @/` annotation — the same
//! parser the verifier runs, at the revision `Cargo.toml` and
//! `nix/pancake2viper.nix` share. This module is `foreign::c::acsl`'s
//! counterpart for Viper: the `ir::Expr` of each `requires`/`ensures`
//! becomes a [`Term`] of [`crate::foreign::contract`].
//!
//! The subset matches C's: integer and boolean literals, parameters,
//! `retval`, `old(…)`, `+ - * / %`, the signed comparisons (`<+` and friends
//! are unsigned), `==`/`!=`, `! && ||` and `c ? a : b`. Permissions,
//! quantifiers, the heap, implication, calls, bit operators and shifts are
//! rejected by name. Any other annotation (`trusted`, an invariant) is the
//! verifier's and is not read.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Result};
use pancake2viper::annotation::parse_annot;
use pancake2viper::ir::{AnnotationType, BinOpType, Expr, Quantifier, UnOpType};

use super::Pancake;
use crate::base::FfnId;
use crate::foreign::contract::{FnContract, Term, UnaryOp};
use crate::foreign::{ForeignContract, ForeignFn, ForeignLang, ForeignModule, Lift};

impl Lift for Pancake {
    fn notation(&self) -> &'static str {
        "Pancake"
    }

    fn lift(
        &self,
        module: &ForeignModule,
        functions: &[(FfnId, &str)],
        consts: &[&str],
    ) -> Result<HashMap<FfnId, FnContract>> {
        let mut out = HashMap::new();
        for &(id, name) in functions {
            let f = module.export(name).expect("a called function is exported");
            if let Some(found) = module.contracts.get(name) {
                out.insert(id, from_foreign(f, found, consts)?);
            }
        }
        Ok(out)
    }
}

/// The contract of a Pancake function from its `requires`/`ensures`
/// annotations; any other annotation is the verifier's and is not read.
/// `consts` are the `.fis` constants a clause may name besides the
/// parameters.
///
/// # Errors
///
/// A clause pancake2viper cannot parse, or outside the subset; an identifier
/// that is neither a parameter nor a constant (Pancake globals and the heap
/// are not modelled); or a contract [`FnContract::from_clauses`] rejects.
pub fn from_foreign(
    func: &ForeignFn,
    found: &ForeignContract,
    consts: &[&str],
) -> Result<FnContract> {
    let annotations = &found.contracts;
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| p.name.clone().unwrap_or_default())
        .collect();
    let mut requires = Vec::new();
    let mut ensures = Vec::new();

    for annotation in annotations {
        let text = annotation.text.trim();
        let parsed = parse(text).map_err(|e| anyhow!("function `{}`: {e}", func.name))?;
        let clauses = match parsed.typ {
            AnnotationType::Precondition => &mut requires,
            AnnotationType::Postcondition => &mut ensures,
            _ => continue,
        };
        let t = lift(&parsed.expr)
            .map_err(|e| anyhow!("function `{}`: contract clause `{text}` {e}", func.name))?;
        check_identifiers(&func.name, text, &t, &params, consts)?;
        clauses.push(t);
    }

    FnContract::from_clauses(
        ForeignLang::Pancake,
        func.name.clone(),
        params,
        requires,
        ensures,
        found.impurity.clone(),
    )
}

/// One annotation, as pancake2viper parses it. `true`: the whole text must
/// parse (the other rule stops at the first unreadable token).
fn parse(text: &str) -> Result<pancake2viper::ir::Annotation> {
    parse_annot(text, true).map_err(|e| anyhow!("cannot parse contract clause `{text}`:\n{e}"))
}

/// A pancake2viper expression as a [`Term`].
fn lift(e: &Expr) -> Result<Term> {
    Ok(match e {
        Expr::Const(n) => Term::Int(i128::from(*n)),
        Expr::BoolLit(b) => Term::Bool(*b),
        Expr::Var(v) if v.name == "retval" => Term::RetVal,
        Expr::Var(v) => Term::Param(v.name.clone()),
        Expr::Old(old) => Term::Old(Box::new(lift(&old.expr)?)),
        Expr::UnOp(u) => Term::Unary {
            op: match u.optype {
                UnOpType::Neg => UnaryOp::Not,
                UnOpType::Minus => UnaryOp::Neg,
            },
            operand: Box::new(lift(&u.right)?),
        },
        Expr::BinOp(b) => {
            let op = match b.optype {
                BinOpType::Add => "+",
                BinOpType::Sub => "-",
                BinOpType::Mul => "*",
                BinOpType::Div => "/",
                BinOpType::Modulo => "%",
                BinOpType::PancakeEqual => "==",
                BinOpType::PancakeNotEqual => "!=",
                BinOpType::SignedLt => "<",
                BinOpType::SignedLte => "<=",
                BinOpType::SignedGt => ">",
                BinOpType::SignedGte => ">=",
                BinOpType::BoolAnd => "&&",
                BinOpType::BoolOr => "||",
                BinOpType::Lt => return Err(outside("the unsigned comparison `<+`")),
                BinOpType::Lte => return Err(outside("the unsigned comparison `<=+`")),
                BinOpType::Gt => return Err(outside("the unsigned comparison `>+`")),
                BinOpType::Gte => return Err(outside("the unsigned comparison `>=+`")),
                BinOpType::Imp => return Err(outside("implication `==>`")),
                BinOpType::Iff => return Err(outside("equivalence `<==>`")),
                BinOpType::ViperEqual => return Err(outside("Viper equality `===`")),
                BinOpType::ViperNotEqual => return Err(outside("Viper inequality `!==`")),
                BinOpType::BitAnd => return Err(outside("the bit operator `&`")),
                BinOpType::BitOr => return Err(outside("the bit operator `|`")),
                BinOpType::BitXor => return Err(outside("the bit operator `^`")),
            };
            Term::binary(op, lift(&b.left)?, lift(&b.right)?)
        }
        Expr::Ternary(t) => Term::Ternary {
            cond: Box::new(lift(&t.cond)?),
            then: Box::new(lift(&t.left)?),
            els: Box::new(lift(&t.right)?),
        },
        Expr::Quantified(q) => {
            return Err(outside(match q.quantifier {
                Quantifier::Forall => "the quantifier `forall`",
                Quantifier::Exists => "the quantifier `exists`",
            }))
        }
        Expr::AccessPredicate(_) | Expr::AccessSlice(_) | Expr::UnfoldingIn(_) => {
            return Err(outside(
                "`acc` (permissions and predicates are not modelled)",
            ))
        }
        Expr::Load(_) | Expr::LoadBits(_) | Expr::BaseAddr | Expr::BytesInWord => {
            return Err(outside("the heap"))
        }
        Expr::FunctionCall(c) => return Err(outside(&format!("a call to `{}(…)`", c.fname))),
        Expr::MethodCall(c) => return Err(outside(&format!("a call to `{}(…)`", c.fname))),
        Expr::Shift(_) => return Err(outside("a shift")),
        other => return Err(outside(&format!("`{other}`"))),
    })
}

fn outside(what: &str) -> anyhow::Error {
    anyhow!(
        "uses {what}, which is outside fic's contract subset \
         (arithmetic, comparisons, `! && ||`, `? :`, `old(…)`, `retval`, parameters)"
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
    use crate::foreign::{Annotation, ForeignParam, ForeignType};

    /// A Pancake export with its annotations, lifted.
    fn build_with(name: &str, params: &[&str], annotations: &[&str]) -> Result<FnContract> {
        let func = ForeignFn {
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
        };
        let found = ForeignContract {
            contracts: annotations
                .iter()
                .map(|t| Annotation {
                    text: (*t).to_string(),
                    span: 0..0,
                })
                .collect(),
            impurity: None,
        };
        from_foreign(&func, &found, &[])
    }

    /// A Pancake export with its `requires`/`ensures`, lifted.
    fn build(
        name: &str,
        params: &[&str],
        requires: &[&str],
        ensures: &[&str],
    ) -> Result<FnContract> {
        let annotations: Vec<String> = requires
            .iter()
            .map(|t| format!("requires {t}"))
            .chain(ensures.iter().map(|t| format!("ensures {t}")))
            .collect();
        let refs: Vec<&str> = annotations.iter().map(String::as_str).collect();
        build_with(name, params, &refs)
    }

    /// One clause's expression, lifted.
    fn lower_text(text: &str) -> Result<Term> {
        lift(&parse(text)?.expr)
    }

    /// A term as a fully parenthesised string, so the precedence
    /// assertions stay readable.
    fn shape(t: &Term) -> String {
        match t {
            Term::Int(n) => n.to_string(),
            Term::Bool(b) => b.to_string(),
            Term::Param(name) => name.clone(),
            Term::RetVal => "retval".to_string(),
            Term::Field { base, name } => format!("{}.{name}", shape(base)),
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
    fn precedence_is_pancake2vipers() {
        let t = lower_text("requires 1 + 2 * 3").unwrap();
        assert_eq!(shape(&t), "(1) + ((2) * (3))");
        let t = lower_text("requires 0 <= r && r < 5").unwrap();
        assert_eq!(shape(&t), "((0) <= (r)) && ((r) < (5))");
        let t = lower_text("requires a - b - c").unwrap();
        assert_eq!(shape(&t), "((a) - (b)) - (c)");
        let t = lower_text("requires !(x == 1) || y >= 2").unwrap();
        assert_eq!(shape(&t), "(!((x) == (1))) || ((y) >= (2))");
        let t = lower_text("requires -x + 0x10").unwrap();
        assert_eq!(shape(&t), "(-(x)) + (16)");
        let t = lower_text(" ensures old(r) + 1 == retval ").unwrap();
        assert_eq!(shape(&t), "((r) + (1)) == (retval)");
        let t = lower_text("ensures c ? true : false").unwrap();
        assert_eq!(shape(&t), "(c) ? (true) : (false)");
    }

    #[test]
    fn a_clause_may_span_lines() {
        let t = lower_text("requires 0 <= r &&\n     r < 10").unwrap();
        assert_eq!(shape(&t), "((0) <= (r)) && ((r) < (10))");
    }

    #[test]
    fn constructs_outside_the_subset_are_named() {
        let err = |text: &str| lower_text(text).unwrap_err().to_string();
        assert!(err("requires forall i: Int :: i >= 0").contains("quantifier `forall`"));
        assert!(err("requires acc(heap[0])").contains("`acc`"));
        assert!(err("requires x ==> y").contains("implication"));
        assert!(err("requires f(x) == 1").contains("call to `f(…)`"));
        assert!(err("requires x & 1").contains("bit operator `&`"));
        assert!(err("requires x <+ y").contains("unsigned comparison `<+`"));
        assert!(err("requires x === y").contains("Viper equality"));
        // Syntax errors are pancake2viper's; `1 +` is not `1`.
        assert!(err("requires 1 +").contains("cannot parse"));
        assert!(err("requires (1").contains("cannot parse"));
        assert!(
            err("assumes x").contains("cannot parse"),
            "not an annotation keyword"
        );
    }

    #[test]
    fn retval_is_the_unique_ensures_equation() {
        let c = build("tally", &["r"], &["0 <= r && r < 5"], &["retval == r + 1"]).unwrap();
        assert_eq!(shape(c.retval.as_ref().unwrap()), "(r) + (1)");
        assert_eq!(c.requires.len(), 1);

        // Flipped equation and old() are fine.
        let c = build("f", &["r"], &[], &["old(r) * 2 == retval"]).unwrap();
        assert_eq!(shape(&c.retval.unwrap()), "(r) * (2)");

        // A range alone gives no deterministic retval.
        let c = build("poll", &[], &[], &["0 <= retval && retval <= 1"]).unwrap();
        assert!(c.retval.is_none());

        // Two equations are ambiguous.
        let err = build("f", &["r"], &[], &["retval == r", "retval == r + 0"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("two `ensures retval == …`"), "{err}");
    }

    #[test]
    fn identifiers_must_be_parameters_and_retval_only_in_ensures() {
        let err = build("f", &["r"], &[], &["retval == r + g"])
            .unwrap_err()
            .to_string();
        assert!(err.contains("`g`, which is neither a parameter"), "{err}");
        let err = build("f", &["r"], &["retval > 0"], &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("only exists after the call"), "{err}");
    }

    #[test]
    fn other_annotations_are_the_verifiers() {
        let c = build_with("f", &["r"], &["trusted", "ensures retval == r"]).unwrap();
        assert_eq!(shape(c.retval.as_ref().unwrap()), "r");
        assert!(c.requires.is_empty(), "{:?}", c.requires);
    }
}
