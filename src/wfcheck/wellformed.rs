//! The entry to the graph checks ([`check_graphs`]), their reporter
//! ([`Graph`]) and the satisfiability procedure behind the guards
//! ([`satisfiable`]).
//!
//! The checks read a graph: its head is the out-edges of `init`, a choice
//! is a location's out-edges, and an edge's guard is the conjunction of the
//! guards pending on it. The graph of `microkit.notified` is checked at its
//! head (`recv_head.rs`) and off it (`guarded_choice.rs`); that of
//! `microkit.protected` off its head, the head being `protected.rs`'s.
//! `Init`'s graph (the Lean's `InitWf`) is not checked.
//!
//! A helper referenced twice is flattened twice: a location whose edges
//! repeat a checked one is skipped, and a finding is reported once per
//! message and span. It names the edge's process and points at the
//! edge's guard, else its event, else the process.
//!
//! [`satisfiable`] over-approximates: a finding may be spurious, a clean
//! result is a proof.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::path::Path;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::{Idx, ProcId, VarRef};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location};
use crate::ccfg::System;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Comm, Event, Expr, ExprKind, ProgramView, Tast, TyEnv};
use crate::ty::width::Width;

/// Check every PD's notified graph (`recv_head.rs`, `guarded_choice.rs`)
/// and, off its head, its protected graph (`guarded_choice.rs`).
///
/// # Errors
///
/// One diagnostic per finding.
pub fn check_graphs(tast: &Tast, system: &System) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, orchestration) in system.programs.iter_enumerated() {
        let mut graph = Graph {
            view: ProgramView::new(tast, pd),
            file: &tast.tenv.pds[pd].fi,
            found: Vec::new(),
        };
        let notified = tast.bodies[pd]
            .entries
            .iter()
            .find(|e| e.platform == "microkit" && e.entry == "notified");
        if let Some(notified) = notified {
            let ccfg = &orchestration.notified;
            // A notified that never receives needs no receive at its head.
            if ccfg.edges.iter().any(Edge::blocks) {
                let head: Vec<&Edge> = ccfg.out_edges(ccfg.init).collect();
                graph.head(notified.process, &head);
            }
            graph.choices(ccfg);
            for edge in ccfg
                .edges
                .iter()
                .filter(|e| e.src != ccfg.init && e.blocks())
            {
                graph.stray_receive(edge);
            }
        }
        if let Some(ccfg) = &orchestration.protected {
            graph.choices(ccfg);
        }
        errors.append(&mut graph.found);
    }
    Diagnostics::finish(errors, ())
}

/// An edge as a choice's check sees it: its process, its guard's key and
/// span, its event's span.
type EdgeShape = (ProcId, Option<(String, Range<usize>)>, Range<usize>);

/// One PD's findings on its graphs, and how they read.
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

    /// The guard rule at every location of `ccfg` but its head, a location
    /// whose edges repeat a checked one skipped.
    fn choices(&mut self, ccfg: &Ccfg) {
        let mut out: BTreeMap<Location, Vec<&Edge>> = BTreeMap::new();
        for edge in ccfg.edges.iter().filter(|e| e.src != ccfg.init) {
            out.entry(edge.src).or_default().push(edge);
        }
        let mut checked = HashSet::new();
        for edges in out.values() {
            if checked.insert(self.shape(edges)) {
                self.choice(edges);
            }
        }
    }

    /// What a choice's verdict and findings depend on, per edge: its
    /// process, its guard (as a key, and where it is) and its event's
    /// span. Two copies of one helper have one shape.
    fn shape(&self, edges: &[&Edge]) -> Vec<EdgeShape> {
        edges
            .iter()
            .map(|e| {
                let guard = e
                    .guard
                    .as_ref()
                    .map(|g| (self.render(g, e.process, true), g.span.clone()));
                (e.process, guard, self.event_span(e))
            })
            .collect()
    }

    /// An edge's guard, else its event, else its process.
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

    /// `e`, written in `process`: by ids when `ids` (a key, a body variable
    /// qualified by its process), else by names.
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
/// written in `process`, evaluates to `truth`.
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
pub(super) fn satisfiable(
    lits: &[(&Expr, ProcId, bool)],
    tenv: &TyEnv,
    render: Render<'_>,
) -> Verdict {
    let mut lowering = Lowering {
        atoms: Vec::new(),
        index: BTreeMap::new(),
        render,
        tenv,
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
    /// The `const`s' values.
    tenv: &'a TyEnv,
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
        let f = match (constant(a, self.tenv), constant(b, self.tenv)) {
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
        match term.ty.width().map(Width::range) {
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

/// The value of an integer literal or a `const`, `-` included.
fn constant(e: &Expr, tenv: &TyEnv) -> Option<i128> {
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => Some(i128::from(*v)),
        ExprKind::Lit(Lit::Hex(v)) => Some(i128::from(*v)),
        ExprKind::Var(VarRef::Const(id)) => tenv.consts[*id].value.integer(),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => constant(operand, tenv).map(|v| -v),
        _ => None,
    }
}
