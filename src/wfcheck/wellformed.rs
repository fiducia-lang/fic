//! The entry to the checks on the notified graph ([`check_graphs`]), what
//! they share ([`Graph`]: the findings, where they point, how a guard
//! reads), and the satisfiability procedure behind the guards
//! ([`satisfiable`]).
//!
//! The checks read the Ccfg of `microkit.notified`, the graph on which
//! `WellFormed.lean` states its conditions. There, what a check on `tast`
//! would have to compute is plain: the head is the out-edges of `init`, a
//! choice is a location's out-edges, an edge's guard is the conjunction of
//! every guard pending on it, and a `default` is the negated guard `rast`
//! desugared it into. `Init`'s graph (the Lean's `InitWf`, a separate
//! condition, not checked) is not read.
//!
//! A helper referenced twice is flattened twice, so its edges repeat: a
//! finding is reported once per message and span. A finding names the
//! process its edge was written in and points at the edge's guard, else its
//! event, else that process's declaration: the edges keep `tast`'s spans.
//!
//! The C backend tries a location's edges in order and hangs when none is
//! enabled, so a violation is a finding, not a type error. The conditions
//! are decided by [`satisfiable`], which can only over-approximate
//! satisfiability: a finding may be spurious, a clean result is a proof.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use crate::ast::{BinaryOp, Lit, PrimitiveType, UnaryOp};
use crate::base::{Idx, ProcId, VarRef};
use crate::ccfg::graph::{Edge, Label, Location};
use crate::ccfg::System;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Comm, Event, Expr, ExprKind, ProgramView, Tast, Ty};

/// Check the notified graph of every PD: its head takes a message
/// (`recv_head.rs`), and its guards decide every other choice
/// (`guarded_choice.rs`).
///
/// # Errors
///
/// One diagnostic per finding: a head that is not receive-headed, a second
/// receive on one channel at the head, a receive off the head, an unguarded
/// edge in a choice, two edges that can both be enabled, a location where
/// none may be, a choice too large to decide.
pub fn check_graphs(tast: &Tast, system: &System) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, orchestration) in system.programs.iter_enumerated() {
        let body = &tast.bodies[pd];
        let Some(notified) = body
            .entries
            .iter()
            .find(|e| e.platform == "microkit" && e.entry == "notified")
        else {
            continue;
        };
        let ccfg = &orchestration.notified;
        let mut graph = Graph {
            view: ProgramView::new(tast, pd),
            file: &tast.tenv.pds[pd].fi,
            found: Vec::new(),
        };
        graph.head(notified.process, ccfg);
        let mut sources: Vec<Location> = ccfg.edges.iter().map(|e| e.src).collect();
        sources.sort_unstable();
        sources.dedup();
        for src in sources.into_iter().filter(|l| *l != ccfg.init) {
            let edges: Vec<&Edge> = ccfg.out_edges(src).collect();
            graph.choice(&edges);
        }
        for edge in ccfg
            .edges
            .iter()
            .filter(|e| e.src != ccfg.init && e.blocks())
        {
            graph.stray_receive(edge);
        }
        errors.append(&mut graph.found);
    }
    Diagnostics::finish(errors, ())
}

/// One notified graph's findings, and how they read.
pub(super) struct Graph<'a> {
    pub(super) view: ProgramView<'a>,
    pub(super) file: &'a Path,
    pub(super) found: Vec<Diagnostic>,
}

impl Graph<'_> {
    /// A finding on an edge written in `process`, once per message and span.
    pub(super) fn report(&mut self, process: ProcId, span: Range<usize>, message: &str) {
        let name = &self.view.body().processes[process].sig.name;
        let message = format!("process `{name}`: {message}");
        if !self
            .found
            .iter()
            .any(|d| d.message() == message && *d.span() == span)
        {
            self.found.push(Diagnostic::at(message, span, self.file));
        }
    }

    /// Where to point for an edge: its guard, else its event, else its
    /// process.
    pub(super) fn span(&self, edge: &Edge) -> Range<usize> {
        edge.guard
            .as_ref()
            .map(|g| g.span.clone())
            .filter(|s| s.end != 0)
            .unwrap_or_else(|| self.event_span(edge))
    }

    /// The edge's event, else its process.
    pub(super) fn event_span(&self, edge: &Edge) -> Range<usize> {
        match &edge.label {
            Some(Label::Event(
                Event::Comp { span, .. }
                | Event::Comm(Comm::Send { span, .. } | Comm::Recv { span, .. }),
            )) => span.clone(),
            _ => self.view.body().processes[edge.process].sig.span.clone(),
        }
    }

    /// `e`, written in `process`, printed: by ids when `ids` (a key: equal
    /// expressions, equal strings, whatever their spans; a body variable
    /// keyed by its process too, as each process has its own), by names for
    /// the reader.
    pub(super) fn render(&self, e: &Expr, process: ProcId, ids: bool) -> String {
        let go = |e: &Expr| self.render(e, process, ids);
        match &e.kind {
            ExprKind::Lit(Lit::Int(v)) => v.to_string(),
            ExprKind::Lit(Lit::Hex(v)) => format!("{v:#x}"),
            ExprKind::Lit(Lit::Bool(v)) => v.to_string(),
            ExprKind::Var(v @ VarRef::Body(_)) if ids => format!("{process:?}.{v:?}"),
            ExprKind::Var(v) if ids => format!("{v:?}"),
            ExprKind::Var(v) => self.view.var(process, *v).to_owned(),
            ExprKind::Vaddr(m) => format!("{}.vaddr", self.view.tenv.mappings[*m].name),
            ExprKind::Paddr(m) => format!("{}.paddr", self.view.tenv.mappings[*m].name),
            ExprKind::Call(call) => {
                let args: Vec<String> = call.args.iter().map(go).collect();
                let callee = if ids {
                    format!("{:?}", call.callee)
                } else {
                    self.view.tenv.ffis[call.callee].name.clone()
                };
                format!("{callee}({})", args.join(", "))
            }
            ExprKind::Cast { expr, ty } => format!("({} as {ty:?})", go(expr)),
            ExprKind::Sizeof { ty, .. } => format!("sizeof({ty:?})"),
            ExprKind::Unary { op, operand } => format!("{}{}", op.symbol(), go(operand)),
            ExprKind::Binary { op, lhs, rhs } => {
                format!("({} {} {})", go(lhs), op.symbol(), go(rhs))
            }
            ExprKind::Field { base, field, .. } if ids => format!("{}.#{field}", go(base)),
            ExprKind::Field { base, field, .. } => {
                format!("{}.{}", go(base), self.view.field(&base.ty, *field).name)
            }
        }
    }
}

/// "when a and b", for a witnessing assignment.
pub(super) fn when(witness: &[String]) -> String {
    if witness.is_empty() {
        "in some state".to_owned()
    } else {
        format!("when {}", witness.join(" and "))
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
pub(super) type Render<'a> = &'a dyn Fn(&Expr, ProcId, bool) -> String;

/// Whether some state makes every `(guard, process, truth)` hold: `guard`,
/// written in `process`, evaluates to `truth`. The satisfiability behind the choice-partition check: is a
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
pub(super) fn satisfiable(lits: &[(&Expr, ProcId, bool)], render: Render<'_>) -> Verdict {
    let mut lowering = Lowering {
        atoms: Vec::new(),
        index: BTreeMap::new(),
        render,
        process: ProcId::new(0),
    };
    let formulas: Vec<Formula> = lits
        .iter()
        .map(|(guard, process, truth)| {
            lowering.process = *process;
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
    /// The process the guard being lowered was written in.
    process: ProcId,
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
                    (self.render)(a, self.process, true),
                    rel.symbol(),
                    (self.render)(b, self.process, true)
                );
                let text = format!(
                    "{} {} {}",
                    (self.render)(a, self.process, false),
                    rel.symbol(),
                    (self.render)(b, self.process, false)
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
        let key = (self.render)(term, self.process, true);
        let text = format!(
            "{} {} {c}",
            (self.render)(term, self.process, false),
            rel.symbol()
        );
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
        let key = format!("o:{}", (self.render)(e, self.process, true));
        let text = (self.render)(e, self.process, false);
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
