//! The ACSL subset fic reads, lifted from Frama-C's typed logic AST.
//!
//! ACSL is C's contract language and the one Frama-C checks. This module
//! parses nothing. Frama-C has already parsed and typed the annotations, and
//! the `fic-acsl` plugin hands over the result as JSON: the `Cil_types`
//! nodes under their constructor names.
//! What is here is the lifting of that tree into the language-neutral
//! [`Term`]s of [`crate::foreign::contract`], which derives the
//! deterministic return value the model uses.
//!
//! The subset: literals, parameters, the
//! return value, `\old`, arithmetic, comparisons, `! && ||`, `? :`. Frama-C
//! has normalised before fic sees anything — a chained `0 <= r < N` is
//! already the conjunction, `N` from a `#define` is already `5`, `\old` is
//! inserted where an `ensures` names a parameter, and every C-to-logic
//! integer promotion is a cast flagged implicit, which lifts to its operand.
//! Quantifiers, memory predicates and accesses (`\valid`, `*p`), implication,
//! bit operators and C casts are outside the subset and are reported by the
//! construct's ACSL name, so a contract never seems to have been read when
//! it was not.
//!
//! Only the default behaviour is read; named behaviours, `assumes`,
//! `terminates` and `exits` are the verifier's. An `assigns` clause is read
//! only for purity: `assigns \nothing;` marks the function side-effect free,
//! which is what lets it appear in a guard; anything else — including no
//! clause at all, since ACSL's default permits everything — makes it impure.
//!
//! # Running Frama-C
//!
//! Once per file with ACSL, at extraction; the `fic-acsl/` plugin prints each
//! specified function as JSON. A failure drops the contracts, leaving the
//! calls opaque. The binary is `$FRAMAC` or `frama-c`; `$FIC_ACSL_PLUGIN`
//! names a plugin build that is not installed.

use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::C;
use crate::base::FfnId;
use crate::foreign::contract::{FnContract, Term, UnaryOp};
use crate::foreign::{ForeignFn, ForeignLang, ForeignModule, Lift};

/// Frama-C's name for the behaviour the top-level clauses belong to.
const DEFAULT_BEHAVIOR: &str = "default!";

/// A function's specification as the `fic-acsl` plugin prints it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FnSpec {
    /// Function name.
    pub name: String,
    /// Formal parameter names, in order.
    pub params: Vec<String>,
    /// The behaviours; the unnamed one is `default!`.
    pub behaviors: Vec<Behavior>,
}

/// One ACSL behaviour.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Behavior {
    /// Behaviour name.
    pub name: String,
    /// `requires` clauses.
    pub requires: Vec<Clause>,
    /// `ensures` clauses, with their termination kind.
    pub ensures: Vec<Ensures>,
    /// The `assigns` clause.
    pub assigns: Assigns,
}

/// One clause: Frama-C's pretty-print of it, and its tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Clause {
    /// The predicate as Frama-C prints it.
    pub text: String,
    /// The `Cil_types` predicate, node by node.
    pub pred: Value,
}

/// One post-condition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ensures {
    /// `Normal`, or `Exits`/`Breaks`/`Continues`/`Returns`.
    pub kind: String,
    /// The predicate as Frama-C prints it.
    pub text: String,
    /// The `Cil_types` predicate.
    pub pred: Value,
}

/// An `assigns` clause.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Assigns {
    /// No clause: `"any"`, anything may be written.
    Any(String),
    /// The written locations; empty for `assigns \nothing`.
    Writes(Vec<Written>),
}

/// One location an `assigns` clause names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Written {
    /// The location as Frama-C prints it.
    pub text: String,
    /// Its `Cil_types` term.
    pub term: Value,
}

impl FnSpec {
    fn default_behavior(&self) -> Option<&Behavior> {
        self.behaviors.iter().find(|b| b.name == DEFAULT_BEHAVIOR)
    }
}

impl Lift for C {
    fn notation(&self) -> &'static str {
        "ACSL"
    }

    // One Frama-C run per file; a failure loses only the contracts.
    fn lift(
        &self,
        module: &ForeignModule,
        functions: &[(FfnId, &str)],
        consts: &[&str],
    ) -> Result<HashMap<FfnId, FnContract>> {
        if module.contracts.is_empty() {
            return Ok(HashMap::new());
        }
        let specs = match specs(&module.file, &module.includes) {
            Ok(specs) => specs,
            Err(e) => {
                eprintln!(
                    "warning: {}: ACSL present but Frama-C could not read it ({e}); \
                     calls into this file stay opaque in the model",
                    module.file.display()
                );
                return Ok(HashMap::new());
            }
        };
        let mut out = HashMap::new();
        for &(id, name) in functions {
            let f = module.export(name).expect("a called function is exported");
            if let Some(spec) = specs.get(name) {
                out.insert(id, from_foreign(f, spec, consts)?);
            }
        }
        Ok(out)
    }
}

/// Build and check the contract of a C function from its specification.
///
/// `consts` are the `.fis` constants a clause may name besides the
/// parameters.
///
/// # Errors
///
/// Only named behaviours; a clause outside the subset;
/// an identifier that is neither a parameter nor a constant; or a contract
/// [`FnContract::from_clauses`] rejects.
pub fn from_foreign(func: &ForeignFn, spec: &FnSpec, consts: &[&str]) -> Result<FnContract> {
    let Some(behavior) = spec.default_behavior() else {
        bail!(
            "function `{}`: only named behaviours; fic reads the default behaviour",
            func.name
        );
    };
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| p.name.clone().unwrap_or_default())
        .collect();
    let mut requires = Vec::new();
    let mut ensures = Vec::new();

    for c in &behavior.requires {
        let t = lower_pred(&c.pred)
            .map_err(|e| anyhow!("function `{}`: `requires {}` {e}", func.name, c.text))?;
        check_identifiers(&func.name, &c.text, &t, &params, consts)?;
        requires.push(t);
    }
    for e in &behavior.ensures {
        // Abrupt-termination post-conditions have no counterpart in a model
        // where the call returns.
        if e.kind != "Normal" {
            continue;
        }
        let t = lower_pred(&e.pred)
            .map_err(|err| anyhow!("function `{}`: `ensures {}` {err}", func.name, e.text))?;
        check_identifiers(&func.name, &e.text, &t, &params, consts)?;
        ensures.push(t);
    }

    let impurity = match &behavior.assigns {
        Assigns::Writes(w) if w.is_empty() => None,
        Assigns::Writes(w) => Some(format!(
            "it assigns `{}`",
            w.iter()
                .map(|x| x.text.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
        Assigns::Any(_) => Some("it has no `assigns` clause, so it may write anything".to_string()),
    };

    FnContract::from_clauses(
        ForeignLang::C,
        func.name.clone(),
        params,
        requires,
        ensures,
        impurity,
    )
}

fn node(v: &Value) -> Result<&str> {
    v.get("node")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("malformed fic-acsl JSON: a node without a `node` field"))
}

fn field<'a>(v: &'a Value, name: &str) -> Result<&'a Value> {
    v.get(name).ok_or_else(|| {
        let kind = node(v).unwrap_or("a node");
        anyhow!("malformed fic-acsl JSON: `{kind}` without `{name}`")
    })
}

fn text_field<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    field(v, name)?
        .as_str()
        .ok_or_else(|| anyhow!("malformed fic-acsl JSON: `{name}` is not a string"))
}

/// A `Cil_types.predicate` as a [`Term`].
fn lower_pred(v: &Value) -> Result<Term> {
    Ok(match node(v)? {
        "Ptrue" => Term::Bool(true),
        "Pfalse" => Term::Bool(false),
        "Prel" => {
            let op = match text_field(v, "rel")? {
                "Rlt" => "<",
                "Rgt" => ">",
                "Rle" => "<=",
                "Rge" => ">=",
                "Req" => "==",
                "Rneq" => "!=",
                other => bail!("malformed fic-acsl JSON: relation `{other}`"),
            };
            Term::binary(
                op,
                lower_term(field(v, "lhs")?)?,
                lower_term(field(v, "rhs")?)?,
            )
        }
        "Pand" => Term::binary(
            "&&",
            lower_pred(field(v, "lhs")?)?,
            lower_pred(field(v, "rhs")?)?,
        ),
        "Por" => Term::binary(
            "||",
            lower_pred(field(v, "lhs")?)?,
            lower_pred(field(v, "rhs")?)?,
        ),
        "Pnot" => Term::Unary {
            op: UnaryOp::Not,
            operand: Box::new(lower_pred(field(v, "pred")?)?),
        },
        "Pif" => Term::Ternary {
            cond: Box::new(lower_cond(field(v, "cond")?)?),
            then: Box::new(lower_pred(field(v, "then")?)?),
            els: Box::new(lower_pred(field(v, "else")?)?),
        },
        "Pat" => at(text_field(v, "label")?, lower_pred(field(v, "pred")?)?)?,
        other => return Err(unsupported(other, v)),
    })
}

/// A `Cil_types.term` as a [`Term`].
fn lower_term(v: &Value) -> Result<Term> {
    Ok(match node(v)? {
        "TConst" => {
            let c = field(v, "const")?;
            match text_field(c, "kind")? {
                "Integer" => Term::Int(
                    text_field(c, "value")?
                        .parse()
                        .map_err(|e| anyhow!("integer constant: {e}"))?,
                ),
                "Boolean" => Term::Bool(
                    field(c, "value")?
                        .as_bool()
                        .ok_or_else(|| anyhow!("malformed fic-acsl JSON: Boolean value"))?,
                ),
                kind => bail!("uses a {kind} constant, which is outside fic's contract subset"),
            }
        }
        "TLval" => {
            let host = field(v, "host")?;
            let base = match text_field(host, "kind")? {
                "TVar" => Term::Param(text_field(host, "name")?.to_string()),
                "TResult" => Term::RetVal,
                _ => bail!("uses a memory access `*p`, which is outside fic's contract subset"),
            };
            // A field of the result, `\result.f`; no other offset.
            // An older fic-acsl reports only `true` for an offset: refused,
            // never read as none.
            let offset = field(v, "offset")?;
            if offset.as_bool() == Some(true) {
                bail!(
                    "uses a field or index access, which this fic-acsl build cannot describe: \
                     rebuild the plugin"
                );
            }
            let offsets = offset.as_array().map(Vec::as_slice).unwrap_or_default();
            if !offsets.is_empty() && base != Term::RetVal {
                bail!(
                    "uses a field or index of a parameter, which is outside fic's contract subset"
                );
            }
            offsets.iter().try_fold(base, |base, offset| {
                if text_field(offset, "kind")? != "TField" {
                    bail!("uses an index access, which is outside fic's contract subset");
                }
                Ok(Term::Field {
                    base: Box::new(base),
                    name: text_field(offset, "name")?.to_string(),
                })
            })?
        }
        "TUnOp" => {
            let op = match text_field(v, "op")? {
                "Neg" => UnaryOp::Neg,
                "LNot" => UnaryOp::Not,
                _ => bail!("uses the bit operator `~`, which is outside fic's contract subset"),
            };
            Term::Unary {
                op,
                operand: Box::new(lower_term(field(v, "term")?)?),
            }
        }
        "TBinOp" => {
            let op = match text_field(v, "op")? {
                "PlusA" => "+",
                "MinusA" => "-",
                "Mult" => "*",
                "Div" => "/",
                "Mod" => "%",
                "Lt" => "<",
                "Gt" => ">",
                "Le" => "<=",
                "Ge" => ">=",
                "Eq" => "==",
                "Ne" => "!=",
                "LAnd" => "&&",
                "LOr" => "||",
                "Shiftlt" => return Err(outside("the bit operator `<<`")),
                "Shiftrt" => return Err(outside("the bit operator `>>`")),
                "BAnd" => return Err(outside("the bit operator `&`")),
                "BOr" => return Err(outside("the bit operator `|`")),
                "BXor" => return Err(outside("the bit operator `^`")),
                _ => return Err(outside("pointer arithmetic")),
            };
            Term::binary(
                op,
                lower_term(field(v, "lhs")?)?,
                lower_term(field(v, "rhs")?)?,
            )
        }
        // Frama-C 33 types the condition as a predicate, 32 as a term.
        "Tif" => Term::Ternary {
            cond: Box::new(lower_cond(field(v, "cond")?)?),
            then: Box::new(lower_term(field(v, "then")?)?),
            els: Box::new(lower_term(field(v, "else")?)?),
        },
        "Tat" => at(text_field(v, "label")?, lower_term(field(v, "term")?)?)?,
        // Frama-C's own promotion of a C integer to a logic integer.
        "TCast" if field(v, "implicit")?.as_bool() == Some(true) => lower_term(field(v, "term")?)?,
        "TCast" => return Err(outside("a C cast")),
        other => return Err(unsupported(other, v)),
    })
}

/// A node that may be either kind: predicate nodes are `P…`, terms `T…`.
fn lower_cond(v: &Value) -> Result<Term> {
    if node(v)?.starts_with('P') {
        lower_pred(v)
    } else {
        lower_term(v)
    }
}

/// `\at(t, L)`: `Old` is the entry value; `Here` is the value itself.
fn at(label: &str, inner: Term) -> Result<Term> {
    match label {
        "Old" => Ok(Term::Old(Box::new(inner))),
        "Here" => Ok(inner),
        other => Err(outside(&format!("the label `{other}`"))),
    }
}

fn outside(what: &str) -> anyhow::Error {
    anyhow!(
        "uses {what}, which is outside fic's contract subset \
         (arithmetic, comparisons, `! && ||`, `? :`, `\\old`, `\\result`, parameters)"
    )
}

/// Name a node fic does not model by its ACSL construct.
fn unsupported(node: &str, v: &Value) -> anyhow::Error {
    let what = match node {
        "Pforall" => r"the quantifier `\forall`".to_string(),
        "Pexists" => r"the quantifier `\exists`".to_string(),
        "Pimplies" => "implication `==>`".to_string(),
        "Piff" => "equivalence `<==>`".to_string(),
        "Pxor" => "exclusive or `^^`".to_string(),
        "Papp" => "a predicate application".to_string(),
        "Plet" | "Tlet" => r"`\let`".to_string(),
        "Pvalid" => r"`\valid`".to_string(),
        "Pvalid_read" => r"`\valid_read`".to_string(),
        "Pinitialized" => r"`\initialized`".to_string(),
        "Pseparated" => r"`\separated`".to_string(),
        "Pfresh" | "Pallocable" | "Pfreeable" | "Pdangling" | "Pobject_pointer" => {
            "a memory-state predicate".to_string()
        }
        "Tapp" => "a logic function application".to_string(),
        "Tlambda" => "a lambda".to_string(),
        "TSizeOf" | "TSizeOfE" | "TSizeOfStr" => "`sizeof`".to_string(),
        "TAlignOf" | "TAlignOfE" => "`alignof`".to_string(),
        "TAddrOf" => "address-of `&`".to_string(),
        "TStartOf" => "an array".to_string(),
        "Tnull" => r"`\null`".to_string(),
        "Trange" | "Tempty_set" | "Tunion" | "Tinter" | "Tcomprehension" => "a set".to_string(),
        "TUpdate" => r"`\with`".to_string(),
        "Tbase_addr" | "Toffset" | "Tblock_length" => "a block-address function".to_string(),
        other => match v.get("text").and_then(Value::as_str) {
            Some(text) => format!("`{text}` ({other})"),
            None => format!("`{other}`"),
        },
    };
    outside(&what)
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

/// What the plugin prints: every function with a user-written specification.
#[derive(Deserialize)]
struct Dump {
    functions: Vec<FnSpec>,
}

/// Every user-written ACSL specification in `file`, by function name.
///
/// # Errors
///
/// Frama-C missing or failing, or the plugin not installed: Frama-C's message.
fn specs(file: &Path, includes: &[PathBuf]) -> Result<HashMap<String, FnSpec>, String> {
    match run(file, includes, env::var("FIC_ACSL_PLUGIN").ok().as_deref()) {
        // An installed plugin was auto-loaded; a second load is refused.
        Err(e) if e.contains("already loaded") => run(file, includes, None),
        other => other,
    }
}

fn run(
    file: &Path,
    includes: &[PathBuf],
    plugin: Option<&str>,
) -> Result<HashMap<String, FnSpec>, String> {
    let binary = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(&binary);
    cmd.arg("-quiet").arg("-no-unicode");
    if let Some(plugin) = plugin {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json");
    // The file's own directory and the include path, as the C reader.
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
    }
    for dir in includes {
        cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
    }
    // As fire's WP run: Frama-C's libc defines `bool` only up to C17.
    cmd.arg("-cpp-extra-args=-std=c17");
    cmd.arg(file);

    let out = cmd
        .output()
        .map_err(|e| format!("could not run `{binary}`: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let log = format!("{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
        let log = log.trim();
        if log.contains("-fic-acsl-json") && log.contains("unknown") {
            return Err(format!(
                "the fic-acsl plugin is not installed (see fic-acsl/README.md): {log}"
            ));
        }
        return Err(log.to_string());
    }
    // The last line is the plugin's; the rest is Frama-C's log.
    let json = stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| {
            "frama-c printed no contract JSON — is the fic-acsl plugin installed? \
             (see fic-acsl/README.md)"
                .to_string()
        })?;
    let dump: Dump = serde_json::from_str(json).map_err(|e| format!("fic-acsl JSON: {e}"))?;
    Ok(dump
        .functions
        .into_iter()
        .map(|f| (f.name.clone(), f))
        .collect())
}

#[cfg(test)]
// The fixture builders take `Value`s by value so a nested tree reads as one.
#[allow(clippy::needless_pass_by_value)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::foreign::{ForeignParam, ForeignType};

    /// A term as a fully parenthesised string, so the assertions below stay
    /// readable.
    fn shape(t: &Term) -> String {
        match t {
            Term::Int(n) => n.to_string(),
            Term::Bool(b) => b.to_string(),
            Term::Param(name) => name.clone(),
            Term::RetVal => r"\result".to_string(),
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

    // Fixtures as the plugin prints them (captured from Frama-C 32 on a
    // header with `#define N 5`).
    fn int(n: i64) -> Value {
        json!({"node": "TConst", "const": {"kind": "Integer", "value": n.to_string()}})
    }
    fn var(name: &str) -> Value {
        json!({"node": "TLval", "host": {"kind": "TVar", "name": name}, "offset": []})
    }
    fn result() -> Value {
        json!({"node": "TLval", "host": {"kind": "TResult"}, "offset": []})
    }
    fn promote(t: Value) -> Value {
        json!({"node": "TCast", "implicit": true, "term": t})
    }
    fn old(t: Value) -> Value {
        json!({"node": "Tat", "label": "Old", "term": t})
    }
    fn rel(r: &str, a: Value, b: Value) -> Value {
        json!({"node": "Prel", "rel": r, "lhs": a, "rhs": b})
    }
    fn binop(op: &str, a: Value, b: Value) -> Value {
        json!({"node": "TBinOp", "op": op, "lhs": a, "rhs": b})
    }
    fn clause(text: &str, pred: Value) -> Clause {
        Clause {
            text: text.into(),
            pred,
        }
    }
    fn ensures(text: &str, pred: Value) -> Ensures {
        Ensures {
            kind: "Normal".into(),
            text: text.into(),
            pred,
        }
    }
    fn nothing() -> Assigns {
        Assigns::Writes(Vec::new())
    }

    type Case = (ForeignFn, FnSpec);

    fn func(name: &str, params: &[&str], behavior: Behavior) -> Case {
        (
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
            },
            FnSpec {
                name: name.to_string(),
                params: params.iter().map(|p| (*p).to_string()).collect(),
                behaviors: vec![behavior],
            },
        )
    }

    fn lift(case: &Case, consts: &[&str]) -> Result<FnContract> {
        from_foreign(&case.0, &case.1, consts)
    }

    fn default(requires: Vec<Clause>, ensures: Vec<Ensures>, assigns: Assigns) -> Behavior {
        Behavior {
            name: DEFAULT_BEHAVIOR.into(),
            requires,
            ensures,
            assigns,
        }
    }

    /// `tally`: `requires 0 <= r < N; ensures \result == r + 1; assigns \nothing;`
    fn tally() -> Case {
        func(
            "tally",
            &["r"],
            default(
                vec![clause(
                    "0 <= r < 5",
                    json!({"node": "Pand",
                        "lhs": rel("Rle", int(0), promote(var("r"))),
                        "rhs": rel("Rlt", promote(var("r")), int(5))}),
                )],
                vec![ensures(
                    r"\result == \old(r) + 1",
                    rel(
                        "Req",
                        promote(result()),
                        binop("PlusA", promote(old(var("r"))), int(1)),
                    ),
                )],
                nothing(),
            ),
        )
    }

    #[test]
    fn frama_c_normalised_clauses_lower_to_the_subset() {
        let c = lift(&tally(), &[]).unwrap();
        // The chained comparison arrived as a conjunction; the macro as 5;
        // the promotions and `\old` vanish.
        assert_eq!(shape(&c.requires[0]), "((0) <= (r)) && ((r) < (5))");
        assert_eq!(shape(c.retval.as_ref().unwrap()), "(r) + (1)");
        assert!(c.impurity.is_none(), "assigns \\nothing is pure");
    }

    #[test]
    fn a_conditional_and_the_logical_operators_lower() {
        let keep = func(
            "keep_playing",
            &["r"],
            default(
                Vec::new(),
                vec![ensures(
                    r"\result == (\old(r) < 5 ? 1 : 0)",
                    rel(
                        "Req",
                        promote(result()),
                        json!({"node": "Tif",
                            "cond": binop("Lt", promote(old(var("r"))), int(5)),
                            "then": int(1), "else": int(0)}),
                    ),
                )],
                nothing(),
            ),
        );
        let c = lift(&keep, &[]).unwrap();
        assert_eq!(shape(c.retval.as_ref().unwrap()), "((r) < (5)) ? (1) : (0)");

        // Frama-C 33 makes the condition a predicate.
        let t = lower_term(&json!({"node": "Tif",
            "cond": rel("Rlt", promote(var("r")), int(5)),
            "then": int(1), "else": int(0)}))
        .unwrap();
        assert_eq!(shape(&t), "((r) < (5)) ? (1) : (0)");

        let t = lower_pred(&json!({"node": "Pnot", "pred":
            json!({"node": "Por",
                "lhs": rel("Req", var("x"), int(1)),
                "rhs": json!({"node": "Pif", "cond": var("c"),
                    "then": {"node": "Ptrue"}, "else": {"node": "Pfalse"}})})}))
        .unwrap();
        assert_eq!(shape(&t), "!(((x) == (1)) || ((c) ? (true) : (false)))");
        let t = lower_term(&json!({"node": "TUnOp", "op": "Neg", "term": var("r")})).unwrap();
        assert_eq!(shape(&t), "-(r)");
    }

    #[test]
    fn a_range_leaves_the_return_free_and_no_assigns_is_impure() {
        let poll = func(
            "poll",
            &[],
            default(
                Vec::new(),
                vec![ensures(
                    r"0 <= \result <= 1",
                    json!({"node": "Pand",
                        "lhs": rel("Rle", int(0), promote(result())),
                        "rhs": rel("Rle", promote(result()), int(1))}),
                )],
                Assigns::Any("any".into()),
            ),
        );
        let c = lift(&poll, &[]).unwrap();
        assert!(c.retval.is_none());
        assert_eq!(
            c.impurity.as_deref(),
            Some("it has no `assigns` clause, so it may write anything")
        );
    }

    /// `\result.origin`: a field chain on the result. An index, or a field of
    /// a parameter, is outside the subset.
    #[test]
    fn a_field_of_the_result_is_read() {
        let field =
            |host: Value, offset: Value| json!({"node": "TLval", "host": host, "offset": offset});
        let origin = json!([{"kind": "TField", "name": "origin"}]);
        assert_eq!(
            lower_term(&field(json!({"kind": "TResult"}), origin.clone())).unwrap(),
            Term::Field {
                base: Box::new(Term::RetVal),
                name: "origin".into()
            }
        );
        let of_param = field(json!({"kind": "TVar", "name": "f"}), origin);
        let err = lower_term(&of_param).unwrap_err().to_string();
        assert!(err.contains("a field or index of a parameter"), "{err}");
        let old = lower_term(&field(json!({"kind": "TResult"}), json!(true))).unwrap_err();
        assert!(old.to_string().contains("rebuild the plugin"), "{old}");
        let index = json!([{"kind": "TIndex", "term": int(0)}]);
        let err = lower_term(&field(json!({"kind": "TResult"}), index))
            .unwrap_err()
            .to_string();
        assert!(err.contains("an index access"), "{err}");
    }

    #[test]
    fn purity_comes_from_assigns() {
        let f = func(
            "bump",
            &[],
            default(
                Vec::new(),
                Vec::new(),
                Assigns::Writes(vec![Written {
                    text: "count".into(),
                    term: var("count"),
                }]),
            ),
        );
        let c = lift(&f, &[]).unwrap();
        assert_eq!(c.impurity.as_deref(), Some("it assigns `count`"));
    }

    #[test]
    fn constructs_outside_the_subset_are_named() {
        let err = |pred: Value| {
            lift(
                &func(
                    "f",
                    &["p"],
                    default(vec![clause("…", pred)], Vec::new(), nothing()),
                ),
                &[],
            )
            .unwrap_err()
            .to_string()
        };
        assert!(err(json!({"node": "Pvalid", "text": r"\valid(p)"})).contains(r"`\valid`"));
        assert!(err(
            json!({"node": "Pimplies", "lhs": {"node": "Ptrue"}, "rhs": {"node": "Ptrue"}})
        )
        .contains("implication"));
        assert!(err(json!({"node": "Pforall", "text": "…"})).contains(r"\forall"));
        let deref =
            json!({"node": "TLval", "host": {"kind": "TMem", "term": var("p")}, "offset": false});
        assert!(err(rel("Req", result(), deref)).contains("memory access"));
        assert!(
            err(rel("Req", result(), binop("BAnd", var("p"), int(1)))).contains("bit operator `&`")
        );
        assert!(err(rel(
            "Req",
            result(),
            json!({"node": "TCast", "implicit": false, "term": var("p")})
        ))
        .contains("a C cast"));
        let novel = err(json!({"node": "Pbrand_new", "text": "something"}));
        assert!(novel.contains("`something` (Pbrand_new)"), "{novel}");
        // The clause is named, so the user can find it.
        assert!(novel.contains("`requires …`"), "{novel}");
    }

    #[test]
    fn identifiers_are_parameters_or_fis_constants() {
        let f = |rhs: &str| {
            func(
                "f",
                &["r"],
                default(
                    Vec::new(),
                    vec![ensures("…", rel("Req", result(), var(rhs)))],
                    nothing(),
                ),
            )
        };
        let err = lift(&f("g"), &[]).unwrap_err().to_string();
        assert!(err.contains("`g`, which is neither a parameter"), "{err}");
        lift(&f("ROUNDS"), &["ROUNDS"]).unwrap();
    }

    #[test]
    fn only_the_default_behaviour_is_read() {
        let mut f = tally();
        f.1.behaviors[0].name = "fast".into();
        let err = lift(&f, &[]).unwrap_err().to_string();
        assert!(err.contains("only named behaviours"), "{err}");

        let mut f = tally();
        f.1.behaviors[0].ensures[0].kind = "Exits".into();
        let c = lift(&f, &[]).unwrap();
        assert!(
            c.retval.is_none(),
            "an `exits` post-condition is not a return value"
        );
    }

    #[test]
    fn the_plugins_json_deserialises() {
        #[derive(Deserialize)]
        struct Dump {
            functions: Vec<FnSpec>,
        }
        let text = r#"{"functions":[{"name":"tally","params":["r"],"behaviors":[{"name":"default!",
            "requires":[{"text":"0 <= r < 5","pred":{"node":"Ptrue"}}],
            "ensures":[{"kind":"Normal","text":"x","pred":{"node":"Ptrue"}}],
            "assigns":[]}]},
            {"name":"poll","params":[],"behaviors":[{"name":"default!","requires":[],"ensures":[],"assigns":"any"}]}]}"#;
        let d: Dump = serde_json::from_str(text).unwrap();
        assert_eq!(d.functions.len(), 2);
        assert!(
            matches!(d.functions[0].behaviors[0].assigns, Assigns::Writes(ref w) if w.is_empty())
        );
        assert!(matches!(
            d.functions[1].behaviors[0].assigns,
            Assigns::Any(_)
        ));
    }

    const HEADER: &str = "#define N 5\n\
         /*@ requires 0 <= r < N;\n\
           @ ensures \\result == r + 1;\n\
           @ assigns \\nothing;\n\
           @*/\n\
         int tally(int r);\n\
         /*@ ensures 0 <= \\result <= 1; */\n\
         int poll(void);\n\
         void plain(void);\n";

    /// Skipped without Frama-C and the plugin: contracts are optional.
    #[test]
    fn frama_c_hands_over_its_typed_specifications() {
        let dir = env::temp_dir().join("fic-framac-test");
        fs::create_dir_all(&dir).expect("temp dir");
        let header = dir.join("io.h");
        fs::write(&header, HEADER).expect("write header");

        let found = match specs(&header, &[]) {
            Ok(found) => found,
            Err(e) if e.contains("could not run") || e.contains("fic-acsl plugin") => {
                eprintln!("skipping: {e}");
                return;
            }
            Err(e) => panic!("frama-c failed: {e}"),
        };
        assert!(!found.contains_key("plain"), "no specification, no entry");

        let tally = found.get("tally").expect("tally has a specification");
        assert_eq!(tally.params, ["r"]);
        // Frama-C has normalised: the macro is expanded, `\old` inserted.
        let b = &tally.behaviors[0];
        assert_eq!(b.requires[0].text, "0 <= r < 5");
        assert_eq!(b.ensures[0].text, r"\result == \old(r) + 1");
        assert!(matches!(&b.assigns, Assigns::Writes(w) if w.is_empty()));

        let contract = from_foreign(
            &ForeignFn {
                name: "tally".into(),
                params: vec![ForeignParam {
                    name: Some("r".into()),
                    ty: ForeignType::Scalar("int".into()),
                }],
                ret: ForeignType::Scalar("int".into()),
                variadic: false,
                span: 0..0,
            },
            tally,
            &[],
        )
        .expect("the typed specification is in fic's subset");
        assert!(contract.retval.is_some(), "a deterministic return value");
        assert!(contract.impurity.is_none(), "assigns \\nothing is pure");

        let poll = found.get("poll").expect("poll has a specification");
        assert_eq!(poll.behaviors[0].ensures.len(), 1);
    }
}
