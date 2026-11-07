//! The walk over the process bodies that the branch-head checks ride on
//! ([`Walk`], [`check_bodies`]), and the satisfiability procedure behind
//! the choice partition ([`satisfiable`]).
//!
//! The walk covers the *notified body*, on which `WellFormed.lean` states
//! its conditions: the process bound to `microkit.notified` and every
//! process it reaches through references, each once. `Init` (the Lean's
//! `InitWf`, a separate condition, not checked) and a process nothing
//! references are not walked. [`Walk`] visits every term of a body once; at
//! a guard outside a choice, and at a choice, it hands the branches to the
//! checks of `branch_head.rs`, which are `impl Walk` blocks there: the Wf3
//! partition, the bare guard, the `default` heads. A finding names the
//! process and points at the branch's guard, else its event, else the
//! process.
//!
//! The C backend tries a choice's edges in order and hangs when none is
//! enabled, and the flattening theorem takes the partition as a hypothesis,
//! so a violation is a finding, not a type error. The conditions are decided
//! by [`satisfiable`], which can only over-approximate satisfiability: a
//! finding may be spurious, a clean result is a proof.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use crate::ast::{BinaryOp, Lit, PrimitiveType, UnaryOp};
use crate::base::ProcId;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Expr, ExprKind, Proc, ProgramView, Tast, Ty};

use super::branch_head::Head;

/// Check the notified body of every PD in one walk: the choice partition
/// and the bare guard (Wf3) and the `default` heads (`defaultRecvFree`).
/// A PD with no `microkit.notified` entry is the backend's diagnostic.
///
/// # Errors
///
/// One diagnostic per finding: per pair of same-head branches that can both
/// fire, per plain choice with a state where no branch fires, per choice
/// too large to decide, per bare guard, and per receive heading a branch
/// beside a `default`.
pub fn check_bodies(tast: &Tast) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, body) in tast.bodies.iter_enumerated() {
        let Some(notified) = body
            .entries
            .iter()
            .find(|e| e.platform == "microkit" && e.entry == "notified")
        else {
            continue;
        };
        let view = ProgramView::new(tast, pd);
        let file = &tast.tenv.pds[pd].fi;
        // The processes reached from `notified`, in the order found.
        let mut reached = vec![notified.process];
        let mut next = 0;
        while let Some(&process) = reached.get(next) {
            next += 1;
            let mut walk = Walk {
                view,
                process,
                file,
                errors: Vec::new(),
            };
            walk.term(&body.processes[process].body);
            errors.append(&mut walk.errors);
            for referenced in references(&body.processes[process].body) {
                if !reached.contains(&referenced) {
                    reached.push(referenced);
                }
            }
        }
    }
    Diagnostics::finish(errors, ())
}

/// The processes `term` references, in order, with repeats.
fn references(term: &Proc) -> Vec<ProcId> {
    fn go(term: &Proc, out: &mut Vec<ProcId>) {
        match term {
            Proc::Skip | Proc::Div | Proc::Decl(_) => {}
            Proc::Ref { process, .. } => out.push(*process),
            Proc::Prefix(_, rest) | Proc::Guard(_, rest) => go(rest, out),
            Proc::Seq(parts) => parts.iter().for_each(|part| go(part, out)),
            Proc::Choice { branches, default } => {
                branches
                    .iter()
                    .chain(default.as_deref())
                    .for_each(|b| go(b, out));
            }
        }
    }
    let mut out = Vec::new();
    go(term, &mut out);
    out
}

/// The walk over one process body.
pub(super) struct Walk<'a> {
    pub(super) view: ProgramView<'a>,
    pub(super) process: ProcId,
    pub(super) file: &'a Path,
    pub(super) errors: Vec<Diagnostic>,
}

impl Walk<'_> {
    fn term(&mut self, term: &Proc) {
        match term {
            Proc::Skip | Proc::Div | Proc::Decl(_) | Proc::Ref { .. } => {}
            Proc::Prefix(_, rest) => self.term(rest),
            Proc::Seq(parts) => {
                for part in parts {
                    self.term(part);
                }
            }
            Proc::Guard(guard, inner) => {
                self.bare_guard(guard);
                self.term(inner);
            }
            Proc::Choice { branches, default } => {
                self.partition(branches, default.is_some());
                if default.is_some() {
                    self.default_heads(branches);
                }
                for branch in branches {
                    self.branch(branch);
                }
                if let Some(arm) = default {
                    self.term(arm);
                }
            }
        }
    }

    /// Inside a branch tree: guards and plain choices are the tree, checked
    /// once at its top, and a leaf is an ordinary term.
    fn branch(&mut self, term: &Proc) {
        match term {
            Proc::Guard(_, inner) => self.branch(inner),
            Proc::Choice {
                branches,
                default: None,
            } => {
                for branch in branches {
                    self.branch(branch);
                }
            }
            leaf => self.term(leaf),
        }
    }

    pub(super) fn report(&mut self, span: Range<usize>, message: &str) {
        let name = &self.view.body().processes[self.process].sig.name;
        self.errors.push(Diagnostic::at(
            format!("process `{name}`: {message}"),
            span,
            self.file,
        ));
    }

    /// Where to point for a branch: its guard, else its event, else its process.
    pub(super) fn span(&self, cond: &Expr, leaf: &Proc) -> Range<usize> {
        if cond.span.end != 0 {
            cond.span.clone()
        } else {
            Head::event_span(leaf).unwrap_or_else(|| self.process_span())
        }
    }

    /// The process's declaration, the fallback span.
    pub(super) fn process_span(&self) -> Range<usize> {
        self.view.body().processes[self.process].sig.span.clone()
    }
}

/// The most atoms enumerated (2ⁿ assignments).
const MAX_ATOMS: usize = 16;

/// What the solver found.
pub(super) enum Verdict {
    /// No state satisfies the conjunction.
    Unsat,
    /// Some state may; the atoms of one such assignment, as text.
    Sat(Vec<String>),
    /// Too many atoms to enumerate.
    Unknown,
}

/// A comparison's relation; `!=`, `>` and `>=` are negations or flips.
#[derive(Clone, Copy, Debug)]
enum Rel {
    Eq,
    Lt,
    Le,
}

impl Rel {
    fn symbol(self) -> &'static str {
        match self {
            Rel::Eq => "==",
            Rel::Lt => "<",
            Rel::Le => "<=",
        }
    }
}

enum Atom {
    /// `term rel c`, the term's type holding `range`.
    Cmp {
        term: String,
        rel: Rel,
        c: i128,
        range: (i128, i128),
        text: String,
    },
    Opaque {
        text: String,
    },
}

impl Atom {
    fn text(&self) -> &str {
        match self {
            Atom::Cmp { text, .. } | Atom::Opaque { text } => text,
        }
    }
}

enum Formula {
    Const(bool),
    Atom(usize),
    Not(Box<Formula>),
    And(Vec<Formula>),
    Or(Vec<Formula>),
}

/// How to print an expression: `true` for its key (ids, no names, so
/// equal expressions give equal strings), `false` for the reader.
pub(super) type Render<'a> = &'a dyn Fn(&Expr, bool) -> String;

/// Whether some state makes every `(guard, truth)` hold: `guard` evaluates
/// to `truth`. The satisfiability behind the choice-partition check: is a
/// conjunction of guards, each asserted true or false, satisfiable in some
/// state?
///
/// A guard is a propositional formula over **atoms**. An atom is a
/// comparison `term ⋈ constant` (`⋈` among `==`, `<`, `<=`; the other
/// three are their negations or flips), or an *opaque* bool: a bool
/// variable, a call, a field, any comparison of two non-constants. Equal
/// atoms (compared without spans) are one atom, so a pure call read twice
/// in one state is one value, as the state is the same.
///
/// The atoms are enumerated, and an assignment counts only if it is
/// consistent: the comparison atoms on one term leave a non-empty integer
/// interval inside the term's type (`x == 1` with `x == 2`, `x < 0` of an
/// unsigned `x`, are not). Opaque atoms are free. So "unsatisfiable" is a
/// proof, and "satisfiable" may be spurious: the check can warn on a good
/// choice, and never stays silent on a bad one. More than [`MAX_ATOMS`]
/// atoms is [`Verdict::Unknown`], never an unsat.
pub(super) fn satisfiable(lits: &[(&Expr, bool)], render: Render<'_>) -> Verdict {
    let mut lowering = Lowering {
        atoms: Vec::new(),
        index: BTreeMap::new(),
        render,
    };
    let formulas: Vec<Formula> = lits
        .iter()
        .map(|(guard, truth)| {
            let f = lowering.lower(guard);
            if *truth {
                f
            } else {
                Formula::Not(Box::new(f))
            }
        })
        .collect();
    let atoms = lowering.atoms;
    if atoms.len() > MAX_ATOMS {
        return Verdict::Unknown;
    }
    for bits in 0u32..(1 << atoms.len()) {
        let value = |i: usize| bits >> i & 1 == 1;
        if formulas.iter().all(|f| eval(f, &value)) && consistent(&atoms, &value) {
            let witness = atoms
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    if value(i) {
                        a.text().to_owned()
                    } else {
                        format!("!({})", a.text())
                    }
                })
                .collect();
            return Verdict::Sat(witness);
        }
    }
    Verdict::Unsat
}

fn eval(f: &Formula, value: &dyn Fn(usize) -> bool) -> bool {
    match f {
        Formula::Const(b) => *b,
        Formula::Atom(i) => value(*i),
        Formula::Not(f) => !eval(f, value),
        Formula::And(fs) => fs.iter().all(|f| eval(f, value)),
        Formula::Or(fs) => fs.iter().any(|f| eval(f, value)),
    }
}

/// Whether the comparison atoms, so assigned, leave every term a value.
fn consistent(atoms: &[Atom], value: &dyn Fn(usize) -> bool) -> bool {
    // Per term: the interval and the points it may not take.
    let mut terms: BTreeMap<&str, ((i128, i128), Vec<i128>)> = BTreeMap::new();
    for (i, atom) in atoms.iter().enumerate() {
        let Atom::Cmp {
            term,
            rel,
            c,
            range,
            ..
        } = atom
        else {
            continue;
        };
        let ((lo, hi), holes) = terms.entry(term).or_insert((*range, Vec::new()));
        match (rel, value(i)) {
            (Rel::Eq, true) => (*lo, *hi) = ((*lo).max(*c), (*hi).min(*c)),
            (Rel::Eq, false) => holes.push(*c),
            (Rel::Lt, true) => *hi = (*hi).min(*c - 1),
            (Rel::Lt, false) => *lo = (*lo).max(*c),
            (Rel::Le, false) => *lo = (*lo).max(*c + 1),
            (Rel::Le, true) => *hi = (*hi).min(*c),
        }
    }
    terms.values().all(|((lo, hi), holes)| {
        let mut holes: Vec<i128> = holes
            .iter()
            .copied()
            .filter(|h| lo <= h && h <= hi)
            .collect();
        holes.sort_unstable();
        holes.dedup();
        lo <= hi && !usize::try_from(hi - lo + 1).is_ok_and(|n| n <= holes.len())
    })
}

struct Lowering<'a> {
    atoms: Vec<Atom>,
    index: BTreeMap<String, usize>,
    render: Render<'a>,
}

impl Lowering<'_> {
    fn lower(&mut self, e: &Expr) -> Formula {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => Formula::Const(*b),
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => Formula::Not(Box::new(self.lower(operand))),
            ExprKind::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            } => Formula::And(vec![self.lower(lhs), self.lower(rhs)]),
            ExprKind::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
            } => Formula::Or(vec![self.lower(lhs), self.lower(rhs)]),
            ExprKind::Binary { op, lhs, rhs } if op.is_comparison() => self.compare(*op, lhs, rhs),
            _ => self.opaque(e),
        }
    }

    /// `lhs op rhs`, normalised to `a rel b` under a possible negation.
    fn compare(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> Formula {
        let (rel, a, b, negate) = match op {
            BinaryOp::Eq => (Rel::Eq, lhs, rhs, false),
            BinaryOp::Ne => (Rel::Eq, lhs, rhs, true),
            BinaryOp::Lt => (Rel::Lt, lhs, rhs, false),
            BinaryOp::Le => (Rel::Le, lhs, rhs, false),
            BinaryOp::Gt => (Rel::Lt, rhs, lhs, false),
            _ => (Rel::Le, rhs, lhs, false),
        };
        let f = match (constant(a), constant(b)) {
            (Some(x), Some(y)) => Formula::Const(match rel {
                Rel::Eq => x == y,
                Rel::Lt => x < y,
                Rel::Le => x <= y,
            }),
            (None, Some(c)) => self.cmp(a, rel, c),
            // `c rel t`: `c == t` is `t == c`; `c < t` is `¬(t <= c)`;
            // `c <= t` is `¬(t < c)`.
            (Some(c), None) => match rel {
                Rel::Eq => self.cmp(b, Rel::Eq, c),
                Rel::Lt => Formula::Not(Box::new(self.cmp(b, Rel::Le, c))),
                Rel::Le => Formula::Not(Box::new(self.cmp(b, Rel::Lt, c))),
            },
            (None, None) => {
                let key = format!(
                    "{} {} {}",
                    (self.render)(a, true),
                    rel.symbol(),
                    (self.render)(b, true)
                );
                let text = format!(
                    "{} {} {}",
                    (self.render)(a, false),
                    rel.symbol(),
                    (self.render)(b, false)
                );
                self.atom(format!("o:{key}"), Atom::Opaque { text })
            }
        };
        if negate {
            Formula::Not(Box::new(f))
        } else {
            f
        }
    }

    /// `term rel c`: a comparison atom, or opaque if `term` is no integer.
    fn cmp(&mut self, term: &Expr, rel: Rel, c: i128) -> Formula {
        let key = (self.render)(term, true);
        let text = format!("{} {} {c}", (self.render)(term, false), rel.symbol());
        match range(&term.ty) {
            Some(range) => self.atom(
                format!("c:{key}|{rel:?}|{c}"),
                Atom::Cmp {
                    term: key,
                    rel,
                    c,
                    range,
                    text,
                },
            ),
            None => self.atom(format!("o:{key}|{rel:?}|{c}"), Atom::Opaque { text }),
        }
    }

    fn opaque(&mut self, e: &Expr) -> Formula {
        let key = format!("o:{}", (self.render)(e, true));
        let text = (self.render)(e, false);
        self.atom(key, Atom::Opaque { text })
    }

    fn atom(&mut self, key: String, atom: Atom) -> Formula {
        let next = self.atoms.len();
        let i = *self.index.entry(key).or_insert(next);
        if i == next {
            self.atoms.push(atom);
        }
        Formula::Atom(i)
    }
}

/// The value of an integer literal, `-` included.
fn constant(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => Some(i128::from(*v)),
        ExprKind::Lit(Lit::Hex(v)) => Some(i128::from(*v)),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => constant(operand).map(|v| -v),
        _ => None,
    }
}

/// The values of an integer type; `None` for a bool, a struct or an array.
fn range(ty: &Ty) -> Option<(i128, i128)> {
    use PrimitiveType as P;
    let unsigned = |bits: u32| Some((0, (1i128 << bits) - 1));
    let signed = |bits: u32| Some((-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1));
    match ty {
        Ty::Prim(P::Int8) => signed(8),
        Ty::Prim(P::Int16) => signed(16),
        Ty::Prim(P::Int32) => signed(32),
        Ty::Prim(P::Int | P::Int64) => signed(64),
        Ty::Prim(P::UInt8 | P::Byte) => unsigned(8),
        Ty::Prim(P::UInt16) => unsigned(16),
        Ty::Prim(P::UInt32) => unsigned(32),
        Ty::Prim(P::UInt | P::UInt64 | P::Address) | Ty::Addr(_) => unsigned(64),
        Ty::Prim(P::Bool) | Ty::Struct(_) | Ty::Array { .. } => None,
    }
}
