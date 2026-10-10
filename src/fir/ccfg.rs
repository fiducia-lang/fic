//! The communicating control-flow graph (Ccfg) of one entry point — the
//! object `Lean4CoreFi`'s `Ccfg.lean` formalises:
//!
//! ```text
//! Edge  (ℓ, g, e, ℓ')   src, guard, at most one event, target
//! Ccfg  (ℓ₀, X, E)       init, exits, edges
//! ```
//!
//! Locations are anonymous numbers. An edge carries at most one event —
//! [`Event`] already unifies computation and channel events — and an
//! event-less edge is a guarded edge to an exit, reduced silently into the
//! next event. A graph is one invocation of its entry point: reaching an
//! exit ends it, and re-invocation is the scheduler's, not an edge.
//!
//! # Lowering: `Process → Ccfg`
//!
//! `Lean4CoreFi`'s `Proc.lower` and `Proc.toCcfg`
//! (`CoreFi/Flattening.lean`) on fic's AST, one arm per equation.
//!
//! `flatten ρ ℓᵢ ℓₒ g` (Lean's `lower`) flattens `ρ` from location `ℓᵢ` under pending guard `g`
//! so that termination of `ρ` reaches `ℓₒ`. One edge per event; a guard
//! pends until the next event edge, a `default` arm runs under the negated
//! branch guards, a tail reference is a back-edge to the referenced
//! process's head, and `;` joins a skip-like operand. Silent edges arise
//! only for `Skip`, a reference in tail position, and a guarded first
//! reference. A graph is one invocation: head `0`, exit `1`, fresh
//! locations from `2`; a reference to the entry process itself ends the
//! invocation.
//!
//! Where Lean has `μX. P` and `X`, fic has named processes: the first
//! reference to a helper flattens its body there (`μ`), a reference while it
//! is being flattened is a back-edge (`X`), and a later reference flattens its
//! own copy.
//!
//! Assumes the well-formedness `pass::welltyped` checks: a process being
//! flattened is referenced only in tail position (`tailRec`), and no receive
//! heads a branch directly under a `default` (`defaultRecvFree`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use anyhow::{bail, Result};
use serde::Serialize;

use crate::ast::{
    BinaryOp, Event, Expr, ExprKind, Fiducia, Lit, Process, ProcessDecl, Program, UnaryOp,
};
use crate::platform::microkit::EntryPoints;

/// A control location: a number, with no store valuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct LocationId(pub usize);

/// An edge `(ℓ, g, e, ℓ')`.
#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    /// Source location.
    pub src: LocationId,
    /// Pending guard. `None` is "no guard", distinct from `[⊤]`.
    pub guard: Option<Expr>,
    /// The event fired: [`Event::CPEvent`] is a computation,
    /// [`Event::CMEvent`] and [`Event::IEVENT`] are communication. `None` is
    /// an event-less edge to an exit.
    pub evt: Option<Event>,
    /// Target location.
    pub target: LocationId,
}

/// The label an edge fires with (Λ^p): its event, plain or under a guard —
/// `ev ℓ | gev g ℓ`. Lean's `PrimEvent` carries the evaluated value of a
/// send or receive; statically the label carries the [`Event`] itself, and
/// the value is the interpreter's.
#[derive(Debug, Clone, Serialize)]
pub enum LocalLabel<'a> {
    /// An unguarded edge's label.
    Ev(&'a Event),
    /// A guarded edge's label `[g]ℓ`.
    Gev(&'a Expr, &'a Event),
}

impl LocalLabel<'_> {
    /// The underlying event.
    pub fn base(&self) -> &Event {
        match self {
            LocalLabel::Ev(e) | LocalLabel::Gev(_, e) => e,
        }
    }
}

impl Edge {
    /// The edge's label: `ev` when unguarded, `gev` when guarded; `None`
    /// for an event-less edge, which has no label of its own.
    pub fn label(&self) -> Option<LocalLabel<'_>> {
        let evt = self.evt.as_ref()?;
        Some(match &self.guard {
            None => LocalLabel::Ev(evt),
            Some(g) => LocalLabel::Gev(g, evt),
        })
    }
}

/// A communicating control-flow graph `(ℓ₀, X, E)`: one entry point, one
/// invocation.
#[derive(Debug, Clone, Serialize)]
pub struct Ccfg {
    /// Where the invocation starts.
    pub init: LocationId,
    /// Where the invocation ends.
    pub exits: BTreeSet<LocationId>,
    /// Every edge, in lowering order.
    pub edges: Vec<Edge>,
    /// Which process or step a location came from. An annotation for
    /// printing and diagnostics, read by nothing semantic.
    pub names: BTreeMap<LocationId, String>,
}

impl Ccfg {
    /// A graph with only its initial location.
    pub fn new(init: LocationId) -> Self {
        Self {
            init,
            exits: BTreeSet::new(),
            edges: Vec::new(),
            names: BTreeMap::new(),
        }
    }
}

/// One protection domain's entry-point graphs.
#[derive(Debug, Clone, Serialize)]
pub struct Orchestration {
    /// The protection domain.
    pub pd_name: String,
    /// `microkit.init`.
    pub init: Ccfg,
    /// `microkit.notified`.
    pub notified: Ccfg,
}

/// Every entry-point graph: head `0`, exit `1`.
const HEAD: LocationId = LocationId(0);
const EXIT: LocationId = LocationId(1);

/// Flatten every protection domain that has a program.
///
/// # Errors
///
/// A program that does not bind both entry points, or references a process
/// it does not declare.
pub fn flatten(fiducia: &Fiducia) -> Result<Vec<Orchestration>> {
    let mut out = Vec::new();
    for pd in &fiducia.system.protection_domains {
        if let Some(p) = fiducia.programs.iter().find(|p| p.pd_name == pd.name) {
            out.push(flatten_pd(&pd.name, &p.program)?);
        }
    }
    Ok(out)
}

/// Flatten one protection domain's program: one graph per entry point.
///
/// # Errors
///
/// As [`flatten`].
pub fn flatten_pd(pd_name: &str, program: &Program) -> Result<Orchestration> {
    let entries = EntryPoints::resolve(pd_name, program)?;
    let by_name: HashMap<&str, &ProcessDecl> = program
        .processes
        .iter()
        .map(|p| (p.name.as_str(), p))
        .collect();
    Ok(Orchestration {
        pd_name: pd_name.to_string(),
        init: to_ccfg(pd_name, entries.init, &by_name)?,
        notified: to_ccfg(pd_name, entries.notified, &by_name)?,
    })
}

/// The graph of one invocation of `entry` (`Proc.toCcfg`).
fn to_ccfg(pd: &str, entry: &ProcessDecl, by_name: &HashMap<&str, &ProcessDecl>) -> Result<Ccfg> {
    let mut flattening = Flattening {
        pd,
        by_name,
        env: vec![(entry.name.as_str(), EXIT)],
        edges: Vec::new(),
        names: BTreeMap::new(),
        next: 2,
    };
    flattening.names.insert(HEAD, entry.name.clone());
    flattening.names.insert(EXIT, "exit".to_string());
    flattening.flatten(&entry.body, HEAD, EXIT, None)?;
    Ok(Ccfg {
        init: HEAD,
        exits: [EXIT].into_iter().collect(),
        edges: flattening.edges,
        names: flattening.names,
    })
}

/// The state of one `toCcfg`: Lean's `env` (process name → loop head, the
/// entry process bound to the exit) and its fresh-location counter.
struct Flattening<'p> {
    pd: &'p str,
    by_name: &'p HashMap<&'p str, &'p ProcessDecl>,
    env: Vec<(&'p str, LocationId)>,
    edges: Vec<Edge>,
    names: BTreeMap<LocationId, String>,
    next: usize,
}

impl<'p> Flattening<'p> {
    fn fresh(&mut self, name: String) -> LocationId {
        let id = LocationId(self.next);
        self.next += 1;
        self.names.insert(id, name);
        id
    }

    fn edge(
        &mut self,
        src: LocationId,
        guard: Option<Expr>,
        evt: Option<Event>,
        target: LocationId,
    ) {
        self.edges.push(Edge {
            src,
            guard,
            evt,
            target,
        });
    }

    /// The head of a process being flattened (Lean `env y`).
    fn head(&self, name: &str) -> Option<LocationId> {
        self.env
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, l)| *l)
    }

    /// The process whose body is being flattened, for diagnostics.
    fn current(&self) -> &str {
        self.env.last().map_or("", |(n, _)| n)
    }

    /// `Proc.lower`, one arm per equation.
    fn flatten(
        &mut self,
        term: &'p Process,
        from: LocationId,
        to: LocationId,
        pending: Option<Expr>,
    ) -> Result<()> {
        match term {
            Process::Skip | Process::Decl(_) => self.edge(from, pending, None, to),
            Process::Div => {
                let hang_at = self.fresh("hang".to_string());
                self.edge(from, pending, Some(hang()), hang_at);
                self.edge(hang_at, None, Some(hang()), hang_at);
            }
            Process::ProcessRef { name, .. } => match self.head(name) {
                Some(head) => self.edge(from, pending, None, head),
                None => self.flatten_ref(name, from, to, pending)?,
            },
            Process::Prefix(evt, rest) => match &**rest {
                Process::Skip | Process::Decl(_) => self.edge(from, pending, Some(evt.clone()), to),
                Process::ProcessRef { name, .. } if self.head(name).is_some() => {
                    let head = self.head(name).expect("checked");
                    self.edge(from, pending, Some(evt.clone()), head);
                }
                rest => {
                    let next = self.fresh(format!("L{}", self.next));
                    self.edge(from, pending, Some(evt.clone()), next);
                    self.flatten(rest, next, to, None)?;
                }
            },
            Process::Guard(guard, inner) => {
                self.flatten(inner, from, to, Some(pend_guard(pending, guard)))?;
            }
            Process::Choice { branches, default } => {
                for branch in branches {
                    self.flatten(branch, from, to, pending.clone())?;
                }
                if let Some(arm) = default {
                    let negated = default_guard(&branches_of(branches));
                    self.flatten(arm, from, to, Some(pend_guard(pending, &negated)))?;
                }
            }
            Process::Seq(parts) => self.flatten_seq(parts, from, to, pending)?,
        }
        Ok(())
    }

    /// `P ; Q` right-nested over fic's n-ary `Seq`, Lean's five cases:
    /// a skip-like operand joins, a bound reference as `Q` sends `P` to its
    /// head, otherwise `P` runs to a fresh location and `Q` from it.
    fn flatten_seq(
        &mut self,
        parts: &'p [Process],
        li: LocationId,
        lo: LocationId,
        g: Option<Expr>,
    ) -> Result<()> {
        let [first, rest @ ..] = parts else {
            self.edge(li, g, None, lo);
            return Ok(());
        };
        if rest.is_empty() {
            return self.flatten(first, li, lo, g);
        }
        if is_skip(first) {
            return self.flatten_seq(rest, li, lo, g);
        }
        if rest.iter().all(is_skip) {
            return self.flatten(first, li, lo, g);
        }
        if let [Process::ProcessRef { name, .. }] = rest {
            if let Some(h) = self.head(name) {
                return self.flatten(first, li, h, g);
            }
        }
        let m = self.fresh(format!("L{}", self.next));
        self.flatten(first, li, m, g)?;
        self.flatten_seq(rest, m, lo, None)
    }

    /// The first reference to a helper: Lean's `μX. P` at this point.
    /// Unguarded, its body starts at `li`; under a guard, a silent guarded
    /// edge to a fresh head first, so the guard is checked once.
    fn flatten_ref(
        &mut self,
        name: &'p str,
        li: LocationId,
        lo: LocationId,
        g: Option<Expr>,
    ) -> Result<()> {
        let Some(decl) = self.by_name.get(name) else {
            bail!(
                "{}: process `{name}` is not declared (referenced from `{}`)",
                self.pd,
                self.current()
            );
        };
        let head = match g {
            None => {
                if li != HEAD {
                    self.names.insert(li, name.to_string());
                }
                li
            }
            Some(g) => {
                let h = self.fresh(name.to_string());
                self.edge(li, Some(g), None, h);
                h
            }
        };
        self.env.push((name, head));
        let r = self.flatten(&decl.body, head, lo, None);
        self.env.pop();
        r
    }
}

/// The reserved name of the computation event `Div` hangs on. A backend
/// prints it as its own idea of divergence; a user event of this name is
/// indistinguishable from `Div`.
pub const HANG: &str = "hang";

/// The `hang` event of `Div`.
fn hang() -> Event {
    Event::CPEvent {
        name: HANG.to_string(),
        carriers: Vec::new(),
        span: 0..0,
    }
}

/// Skip-like: `Skip`, a declaration, or a `;` of skip-likes (`Proc.isSkip`).
fn is_skip(p: &Process) -> bool {
    match p {
        Process::Skip | Process::Decl(_) => true,
        Process::Seq(parts) => parts.iter().all(is_skip),
        _ => false,
    }
}

/// Conjoin `b` onto the pending guard, enclosing guard on the left
/// (`pendGuard`, as `gmerge`).
fn pend_guard(pending: Option<Expr>, guard: &Expr) -> Expr {
    match pending {
        None => guard.clone(),
        Some(pending) => binary(BinaryOp::And, pending, guard.clone()),
    }
}

/// The branches of a choice tree with their firing conditions under the
/// ⊤-guard convention (`branchesOf`): an unguarded leaf is `[⊤]`-guarded,
/// nested guards conjoin, a nested plain choice flattens.
fn branches_of(branches: &[Process]) -> Vec<(Expr, &Process)> {
    fn go<'a>(term: &'a Process, out: &mut Vec<(Expr, &'a Process)>) {
        match term {
            Process::Guard(guard, inner) => {
                let mut sub = Vec::new();
                go(inner, &mut sub);
                out.extend(
                    sub.into_iter()
                        .map(|(cond, leaf)| (binary(BinaryOp::And, guard.clone(), cond), leaf)),
                );
            }
            Process::Choice {
                branches,
                default: None,
            } => {
                for branch in branches {
                    go(branch, out);
                }
            }
            leaf => out.push((lit(Lit::Bool(true)), leaf)),
        }
    }
    let mut out = Vec::new();
    for branch in branches {
        go(branch, &mut out);
    }
    out
}

/// `¬(b₁ ∨ … ∨ bₙ)` over the ⊤-convention branch guards (`defaultGuard`):
/// `Not(foldr Or ⊥)`.
fn default_guard(heads: &[(Expr, &Process)]) -> Expr {
    let disjunction = heads
        .iter()
        .rev()
        .fold(lit(Lit::Bool(false)), |acc, (b, _)| {
            binary(BinaryOp::Or, b.clone(), acc)
        });
    let span = disjunction.span.clone();
    Expr {
        kind: ExprKind::Unary {
            op: UnaryOp::Not,
            operand: Box::new(disjunction),
        },
        span,
    }
}

fn lit(l: Lit) -> Expr {
    Expr {
        kind: ExprKind::Lit(l),
        span: 0..0,
    }
}

fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    let span = span_union(&lhs.span, &rhs.span);
    Expr {
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    }
}

/// The smallest span covering both; a synthesised `0..0` does not widen.
fn span_union(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    match (a.end == 0, b.end == 0) {
        (true, _) => b.clone(),
        (_, true) => a.clone(),
        _ => a.start.min(b.start)..a.end.max(b.end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{CommKind, IrqKind, PdProgram};
    use crate::parser::{parse_program, parse_system};

    fn lit_true() -> Expr {
        Expr {
            kind: ExprKind::Lit(Lit::Bool(true)),
            span: 0..0,
        }
    }

    #[test]
    fn event_less_edge_is_a_guarded_edge_to_an_exit() {
        let mut g = Ccfg::new(LocationId(0));
        g.exits.insert(LocationId(1));
        g.edges.push(Edge {
            src: LocationId(0),
            guard: Some(lit_true()),
            evt: None,
            target: LocationId(1),
        });
        let e = &g.edges[0];
        assert!(e.guard.is_some());
        assert!(e.evt.is_none());
        assert!(g.exits.contains(&e.target));
    }

    #[test]
    fn edge_with_a_channel_event() {
        let e = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CMEvent {
                channel: "ball".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            target: LocationId(1),
        };
        assert!(matches!(e.evt, Some(Event::CMEvent { .. })));
    }

    #[test]
    fn edge_with_a_computation_event() {
        let e = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CPEvent {
                name: "tally".to_string(),
                carriers: vec![],
                span: 0..0,
            }),
            target: LocationId(1),
        };
        assert!(matches!(e.evt, Some(Event::CPEvent { .. })));
    }

    #[test]
    fn edge_with_an_irq_event_and_a_guard() {
        let e = Edge {
            src: LocationId(0),
            guard: Some(lit_true()),
            evt: Some(Event::IEVENT {
                irq: 159,
                kind: IrqKind::Await,
            }),
            target: LocationId(1),
        };
        assert!(e.guard.is_some());
        assert!(matches!(e.evt, Some(Event::IEVENT { .. })));
    }

    #[test]
    fn labels_follow_the_guard_and_the_event() {
        let evt = Event::CPEvent {
            name: "tally".to_string(),
            carriers: vec![],
            span: 0..0,
        };
        let plain = Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(evt.clone()),
            target: LocationId(1),
        };
        assert!(matches!(plain.label(), Some(LocalLabel::Ev(_))));

        let guarded = Edge {
            guard: Some(lit_true()),
            ..plain.clone()
        };
        let label = guarded.label().expect("guarded edge has a label");
        assert!(matches!(label, LocalLabel::Gev(..)));
        assert!(matches!(label.base(), Event::CPEvent { name, .. } if name == "tally"));

        let silent = Edge { evt: None, ..plain };
        assert!(silent.label().is_none());
    }

    #[test]
    fn graph_has_an_init_exits_and_names() {
        let mut g = Ccfg::new(LocationId(0));
        g.names.insert(LocationId(0), "Notified".to_string());
        g.names.insert(LocationId(1), "L1".to_string());
        g.exits.insert(LocationId(1));
        g.edges.push(Edge {
            src: LocationId(0),
            guard: None,
            evt: Some(Event::CMEvent {
                channel: "ball".to_string(),
                kind: CommKind::Recv {
                    var: "x".to_string(),
                },
                span: 0..0,
            }),
            target: LocationId(1),
        });

        assert_eq!(g.init, LocationId(0));
        assert_eq!(g.exits.len(), 1);
        assert_eq!(g.edges.len(), 1);
        assert_eq!(g.names[&LocationId(0)], "Notified");
    }

    #[test]
    fn orchestration_wraps_init_and_notified() {
        let orch = Orchestration {
            pd_name: "dd".to_string(),
            init: Ccfg::new(LocationId(0)),
            notified: Ccfg::new(LocationId(0)),
        };
        assert_eq!(orch.pd_name, "dd");
        assert!(orch.init.edges.is_empty());
        assert!(orch.notified.exits.is_empty());
    }

    /// Flatten the process `name` of an inline `.fi` as an entry point.
    fn graph(src: &str, name: &str) -> Result<Ccfg> {
        let program = parse_program(src).expect("fi parses");
        let by_name: HashMap<&str, &ProcessDecl> = program
            .processes
            .iter()
            .map(|p| (p.name.as_str(), p))
            .collect();
        to_ccfg("pd", by_name[name], &by_name)
    }

    /// An edge as `(src, guard, event, target)` with guards and events
    /// printed structurally, spans ignored.
    fn shape(e: &Edge) -> (usize, String, String, usize) {
        (
            e.src.0,
            e.guard.as_ref().map_or(String::new(), expr_str),
            e.evt.as_ref().map_or(String::new(), evt_str),
            e.target.0,
        )
    }

    fn shapes(g: &Ccfg) -> Vec<(usize, String, String, usize)> {
        g.edges.iter().map(shape).collect()
    }

    fn expr_str(e: &Expr) -> String {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
            ExprKind::Lit(Lit::Int(i)) => i.to_string(),
            ExprKind::Lit(Lit::Hex(h)) => format!("{h:#x}"),
            ExprKind::Var(v) => v.clone(),
            ExprKind::Unary { op, operand } => format!(
                "{}{}",
                match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                    UnaryOp::BitNot => "~",
                },
                expr_str(operand)
            ),
            ExprKind::Binary { op, lhs, rhs } => format!(
                "({} {} {})",
                expr_str(lhs),
                match op {
                    BinaryOp::And => "&&",
                    BinaryOp::Or => "||",
                    BinaryOp::Lt => "<",
                    BinaryOp::Eq => "==",
                    other => panic!("no printer for {other:?} in these tests"),
                },
                expr_str(rhs)
            ),
            other => panic!("no printer for {other:?} in these tests"),
        }
    }

    fn evt_str(e: &Event) -> String {
        match e {
            Event::CPEvent { name, carriers, .. } => {
                if carriers.is_empty() {
                    name.clone()
                } else {
                    format!("{name}.{}", carriers.join("."))
                }
            }
            Event::CMEvent { channel, kind, .. } => match kind {
                CommKind::Recv { var } => format!("{channel}?{var}"),
                CommKind::Send { expr } => format!("{channel}!{}", expr_str(expr)),
            },
            Event::IEVENT { irq, kind } => match kind {
                IrqKind::Await => format!("irq?{irq}"),
                IrqKind::Ack => format!("irq!{irq}"),
            },
        }
    }

    fn e(src: usize, guard: &str, evt: &str, target: usize) -> (usize, String, String, usize) {
        (src, guard.to_string(), evt.to_string(), target)
    }

    // ── Lean's three `decide` examples ─────────────────────────────────

    #[test]
    fn two_event_loop() {
        // μX. c?x → a → X
        let g = graph(
            "proc Notified() { Loop(); }\nproc Loop() { c?x -> a -> Loop(); }",
            "Notified",
        )
        .unwrap();
        assert_eq!(shapes(&g), [e(0, "", "c?x", 2), e(2, "", "a", 0)]);
        assert_eq!(g.init, LocationId(0));
        assert!(g.exits.contains(&LocationId(1)));
    }

    #[test]
    fn tail_reference_after_a_sequence_joins_the_head() {
        // μX. a → (b → Skip ; X) flattens as μX. a → b → X
        let g = graph(
            "proc Notified() { Loop(); }\nproc Loop() { a -> b -> Skip; Loop(); }",
            "Notified",
        )
        .unwrap();
        assert_eq!(shapes(&g), [e(0, "", "a", 2), e(2, "", "b", 0)]);
    }

    #[test]
    fn diode_body() {
        let src = "proc Notified() { o2d?pkt -> Drain(); Notified(); }\n\
                   proc Drain() {\n\
                       [hm && !full] fwd -> d2i!pkt -> next -> Drain()\n\
                    [] [hm && full] drop -> Skip\n\
                    default Skip;\n\
                   }";
        let g = graph(src, "Notified").unwrap();
        assert_eq!(
            shapes(&g),
            [
                e(0, "", "o2d?pkt", 2),
                e(2, "(hm && !full)", "fwd", 3),
                e(3, "", "d2i!pkt", 4),
                e(4, "", "next", 2),
                e(2, "(hm && full)", "drop", 1),
                e(
                    2,
                    "!(((hm && !full) && true) || (((hm && full) && true) || false))",
                    "",
                    1
                ),
            ]
        );
        assert_eq!(g.names[&LocationId(2)], "Drain");
    }

    // ── The other equations ────────────────────────────────────────────

    #[test]
    fn guarded_skip_is_a_guarded_silent_edge_to_the_exit() {
        let g = graph("proc Notified() { a -> Skip; [b] Skip; }", "Notified").unwrap();
        // `a → Skip ; [b] Skip`: `a` to a fresh location, then the guarded exit.
        assert_eq!(shapes(&g), [e(0, "", "a", 2), e(2, "b", "", 1)]);
    }

    #[test]
    fn entry_self_reference_ends_the_invocation() {
        let g = graph("proc Notified() { c?x -> Notified(); }", "Notified").unwrap();
        assert_eq!(shapes(&g), [e(0, "", "c?x", 1)]);
        let g = graph(
            "proc Notified() { c?x -> a -> Skip; Notified(); }",
            "Notified",
        )
        .unwrap();
        assert_eq!(shapes(&g), [e(0, "", "c?x", 2), e(2, "", "a", 1)]);
    }

    #[test]
    fn guarded_first_reference_checks_the_guard_once() {
        // `[b] μX. P`: a guarded silent edge to a fresh head, the loop unguarded.
        let g = graph(
            "proc Notified() { [b] Loop(); }\nproc Loop() { a -> Loop(); }",
            "Notified",
        )
        .unwrap();
        assert_eq!(shapes(&g), [e(0, "b", "", 2), e(2, "", "a", 2)]);
        assert_eq!(g.names[&LocationId(2)], "Loop");
    }

    #[test]
    fn a_helper_referenced_twice_is_flattened_twice() {
        let g = graph(
            "proc Notified() { a -> Step(); b -> Step(); }\nproc Step() { s -> Skip; }",
            "Notified",
        )
        .unwrap();
        assert_eq!(
            shapes(&g),
            [
                e(0, "", "a", 3),
                e(3, "", "s", 2),
                e(2, "", "b", 4),
                e(4, "", "s", 1)
            ]
        );
    }

    #[test]
    fn div_hangs() {
        let g = graph("proc Notified() { a -> Div; }", "Notified").unwrap();
        assert_eq!(
            shapes(&g),
            [e(0, "", "a", 2), e(2, "", "hang", 3), e(3, "", "hang", 3)]
        );
        assert_eq!(g.names[&LocationId(3)], "hang");
    }

    #[test]
    fn declarations_are_skip_like() {
        let g = graph("proc Notified() { n: int; a -> Skip; m: int; }", "Notified").unwrap();
        assert_eq!(shapes(&g), [e(0, "", "a", 1)]);
    }

    #[test]
    fn default_after_an_unguarded_branch_is_never_taken() {
        let g = graph(
            "proc Notified() { a -> Skip [] [b] c -> Skip default d -> Skip; }",
            "Notified",
        )
        .unwrap();
        assert_eq!(
            shapes(&g),
            [
                e(0, "", "a", 1),
                e(0, "b", "c", 1),
                e(0, "!(true || ((b && true) || false))", "d", 1)
            ]
        );
    }

    // ── Entry points and real fixtures ─────────────────────────────────

    fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
        let system = parse_system(fis).expect("fis parses");
        let programs = programs
            .iter()
            .map(|(pd, src)| PdProgram {
                pd_name: (*pd).to_string(),
                program: parse_program(src).expect("fi parses"),
            })
            .collect();
        Fiducia { system, programs }
    }

    #[test]
    fn flatten_pd_gives_one_graph_per_entry_point() {
        let f = project(
            "ProtectionDomain ping(100);",
            &[(
                "ping",
                "@bind(microkit.init)\nproc Init() { ball!0 -> Skip; }\n\
                 @bind(microkit.notified)\nproc Notified() { ball?x -> Notified(); }",
            )],
        );
        let orch = flatten_pd("ping", &f.programs[0].program).unwrap();
        assert_eq!(shapes(&orch.init), [e(0, "", "ball!0", 1)]);
        assert_eq!(shapes(&orch.notified), [e(0, "", "ball?x", 1)]);
        assert_eq!(orch.init.names[&LocationId(0)], "Init");
    }

    #[test]
    fn flatten_skips_pds_without_a_program() {
        let f = project("ProtectionDomain mapping_only(50);", &[]);
        assert!(flatten(&f).unwrap().is_empty());
    }

    /// Every location an edge targets is a source, the exit, or a `hang`.
    fn assert_closed(g: &Ccfg) {
        for edge in &g.edges {
            let t = edge.target;
            assert!(
                t == EXIT
                    || g.edges.iter().any(|f| f.src == t)
                    || g.names.get(&t).is_some_and(|n| n == "hang"),
                "dangling target {t:?} ({:?})",
                g.names.get(&t)
            );
        }
    }

    #[test]
    fn real_demos_flatten() {
        for (pd, path) in [
            ("ping", "demo/pingpong/ping.fi"),
            ("pong", "demo/pingpong/pong.fi"),
            ("dd", "demo/datadiode/dd.fi"),
            ("eth_inner", "demo/datadiode/eth_inner.fi"),
            ("eth_outer", "demo/datadiode/eth_outer.fi"),
        ] {
            let src = std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
                .expect("demo file");
            let program = parse_program(&src).expect("demo parses");
            let orch = flatten_pd(pd, &program).unwrap_or_else(|e| panic!("{pd}: {e}"));
            assert_closed(&orch.init);
            assert_closed(&orch.notified);
            assert!(
                orch.notified.edges.iter().any(|e| e.target == EXIT),
                "{pd}: notified never reaches the exit"
            );
        }
    }
}
