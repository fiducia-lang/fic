//! `Process → Ccfg`: `Lean4CoreFi`'s `Proc.lower` and `Proc.toCcfg`
//! (`CoreFi/Flattening.lean`) on fic's resolved AST, one arm per equation.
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
//! own copy, its edges still recording the process they were written in.
//!
//! Assumes the well-formedness `pass::welltyped` checks: a process being
//! flattened is referenced only in tail position (`tailRec`), and no receive
//! heads a branch directly under a `default` (`defaultRecvFree`).

use std::collections::BTreeMap;
use std::ops::Range;

use anyhow::Result;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::platform::microkit::EntryPoints;
use crate::rast::{Expr, ExprKind, Proc, ProcId, Program, Rast};

use super::graph::{Ccfg, Edge, LocationId, Orchestration, Step};

/// Every entry-point graph: head `0`, exit `1`.
const HEAD: LocationId = LocationId(0);
const EXIT: LocationId = LocationId(1);

/// Flatten every protection domain that has a program.
///
/// # Errors
///
/// A program that does not bind both entry points.
pub fn flatten(rast: &Rast) -> Result<Vec<Orchestration>> {
    let mut out = Vec::new();
    for (id, _) in rast.pds.iter_enumerated() {
        if let Some(program) = rast.program(id) {
            out.push(flatten_pd(rast, program)?);
        }
    }
    Ok(out)
}

/// Flatten one protection domain's program: one graph per entry point.
///
/// # Errors
///
/// As [`flatten`].
pub fn flatten_pd(rast: &Rast, program: &Program) -> Result<Orchestration> {
    let pd_name = &rast.pds[program.pd].name;
    let entries = EntryPoints::resolve(pd_name, program)?;
    Ok(Orchestration {
        pd_name: pd_name.clone(),
        init: to_ccfg(program, entries.init),
        notified: to_ccfg(program, entries.notified),
    })
}

/// The graph of one invocation of `entry` (`Proc.toCcfg`).
fn to_ccfg(program: &Program, entry: ProcId) -> Ccfg {
    let mut flattening = Flattening {
        program,
        env: vec![(entry, EXIT)],
        edges: Vec::new(),
        names: BTreeMap::new(),
        next: 2,
    };
    flattening
        .names
        .insert(HEAD, program.processes[entry].name.clone());
    flattening.names.insert(EXIT, "exit".to_string());
    flattening.flatten(&program.processes[entry].body, HEAD, EXIT, None);
    Ccfg {
        init: HEAD,
        exits: [EXIT].into_iter().collect(),
        edges: flattening.edges,
        names: flattening.names,
    }
}

/// The state of one `toCcfg`: Lean's `env` (process → loop head, the entry
/// process bound to the exit) and its fresh-location counter.
struct Flattening<'p> {
    program: &'p Program,
    env: Vec<(ProcId, LocationId)>,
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

    /// An edge written in the process being flattened.
    fn edge(
        &mut self,
        src: LocationId,
        guard: Option<Expr>,
        evt: Option<Step>,
        target: LocationId,
    ) {
        let (process, _) = *self.env.last().expect("the entry is always bound");
        self.edges.push(Edge {
            src,
            process,
            guard,
            evt,
            target,
        });
    }

    /// The head of a process being flattened (Lean `env y`).
    fn head(&self, process: ProcId) -> Option<LocationId> {
        self.env
            .iter()
            .rev()
            .find(|(p, _)| *p == process)
            .map(|(_, l)| *l)
    }

    /// `Proc.lower`, one arm per equation.
    fn flatten(&mut self, term: &'p Proc, from: LocationId, to: LocationId, pending: Option<Expr>) {
        match term {
            Proc::Skip | Proc::Decl(_) => self.edge(from, pending, None, to),
            Proc::Div => {
                let hang_at = self.fresh("hang".to_string());
                self.edge(from, pending, Some(Step::Hang), hang_at);
                self.edge(hang_at, None, Some(Step::Hang), hang_at);
            }
            Proc::Ref { process, .. } => match self.head(*process) {
                Some(head) => self.edge(from, pending, None, head),
                None => self.flatten_ref(*process, from, to, pending),
            },
            Proc::Prefix(event, rest) => {
                let step = Some(Step::Event(event.clone()));
                match &**rest {
                    Proc::Skip | Proc::Decl(_) => self.edge(from, pending, step, to),
                    Proc::Ref { process, .. } if self.head(*process).is_some() => {
                        let head = self.head(*process).expect("checked");
                        self.edge(from, pending, step, head);
                    }
                    rest => {
                        let next = self.fresh(format!("L{}", self.next));
                        self.edge(from, pending, step, next);
                        self.flatten(rest, next, to, None);
                    }
                }
            }
            Proc::Guard(guard, inner) => {
                self.flatten(inner, from, to, Some(pend_guard(pending, guard)));
            }
            Proc::Choice { branches, default } => {
                for branch in branches {
                    self.flatten(branch, from, to, pending.clone());
                }
                if let Some(arm) = default {
                    let negated = default_guard(&branches_of(branches));
                    self.flatten(arm, from, to, Some(pend_guard(pending, &negated)));
                }
            }
            Proc::Seq(parts) => self.flatten_seq(parts, from, to, pending),
        }
    }

    /// `P ; Q` right-nested over fic's n-ary `Seq`, Lean's five cases:
    /// a skip-like operand joins, a bound reference as `Q` sends `P` to its
    /// head, otherwise `P` runs to a fresh location and `Q` from it.
    fn flatten_seq(&mut self, parts: &'p [Proc], li: LocationId, lo: LocationId, g: Option<Expr>) {
        let [first, rest @ ..] = parts else {
            self.edge(li, g, None, lo);
            return;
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
        if let [Proc::Ref { process, .. }] = rest {
            if let Some(h) = self.head(*process) {
                return self.flatten(first, li, h, g);
            }
        }
        let m = self.fresh(format!("L{}", self.next));
        self.flatten(first, li, m, g);
        self.flatten_seq(rest, m, lo, None);
    }

    /// The first reference to a helper: Lean's `μX. P` at this point.
    /// Unguarded, its body starts at `li`; under a guard, a silent guarded
    /// edge to a fresh head first, so the guard is checked once.
    fn flatten_ref(&mut self, process: ProcId, li: LocationId, lo: LocationId, g: Option<Expr>) {
        let decl = &self.program.processes[process];
        let head = match g {
            None => {
                if li != HEAD {
                    self.names.insert(li, decl.name.clone());
                }
                li
            }
            Some(g) => {
                let h = self.fresh(decl.name.clone());
                self.edge(li, Some(g), None, h);
                h
            }
        };
        self.env.push((process, head));
        self.flatten(&decl.body, head, lo, None);
        self.env.pop();
    }
}

/// Skip-like: `Skip`, a declaration, or a `;` of skip-likes (`Proc.isSkip`).
fn is_skip(p: &Proc) -> bool {
    match p {
        Proc::Skip | Proc::Decl(_) => true,
        Proc::Seq(parts) => parts.iter().all(is_skip),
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
fn branches_of(branches: &[Proc]) -> Vec<(Expr, &Proc)> {
    fn go<'a>(term: &'a Proc, out: &mut Vec<(Expr, &'a Proc)>) {
        match term {
            Proc::Guard(guard, inner) => {
                let mut sub = Vec::new();
                go(inner, &mut sub);
                out.extend(
                    sub.into_iter()
                        .map(|(cond, leaf)| (binary(BinaryOp::And, guard.clone(), cond), leaf)),
                );
            }
            Proc::Choice {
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
fn default_guard(heads: &[(Expr, &Proc)]) -> Expr {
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
    use std::path::Path;

    use super::*;
    use crate::ast::IrqKind;
    use crate::foreign::ForeignModules;
    use crate::frontend::{front_end, parse};
    use crate::rast::tree::built;
    use crate::rast::{Comm, Event, Idx, ProgId, ProgramView};

    const FIS: &str = "ProtectionDomain pd(100);\n\
                       ProtectionDomain peer(101);\n\
                       Chan c = peer <-> pd;\n\
                       Chan ball = peer <-> pd;\n\
                       Chan o2d = peer <-> pd;\n\
                       Chan d2i = pd <-> peer;";

    /// The events and guard variables the fixtures use.
    const DECLS: &str = "hm: bool; full: bool; b: bool;\n\
                         evt a: {}\nevt b: {}\nevt s: {}\nevt d: {}\nevt fwd: {}\nevt next: {}\nevt drop: {}\n";

    /// An edge as `(src, guard, step, target)`, names printed, spans ignored.
    type Shape = (usize, String, String, usize);

    /// The resolved project of `pd`'s program `fi`, the fixture
    /// declarations appended.
    fn project(fi: &str) -> Rast {
        built(FIS, &[("pd", &format!("{fi}\n{DECLS}"))])
            .expect("builds")
            .0
    }

    /// Flatten the process `name` of `pd`'s program `fi` as an entry point.
    fn graph(fi: &str, name: &str) -> (Ccfg, Vec<Shape>) {
        let rast = project(fi);
        let program = &rast.programs[ProgId::new(0)];
        let (entry, _) = program
            .processes
            .iter_enumerated()
            .find(|(_, p)| p.name == name)
            .expect("declared");
        let g = to_ccfg(program, entry);
        let shapes = shapes(&rast, program, &g);
        (g, shapes)
    }

    fn shapes(rast: &Rast, program: &Program, g: &Ccfg) -> Vec<Shape> {
        let names = ProgramView {
            rast,
            program,
            foreign: ForeignModules::none(),
        };
        g.edges
            .iter()
            .map(|e| {
                (
                    e.src.0,
                    e.guard
                        .as_ref()
                        .map_or(String::new(), |g| expr(names, e.process, g)),
                    e.evt
                        .as_ref()
                        .map_or(String::new(), |s| step(names, e.process, s)),
                    e.target.0,
                )
            })
            .collect()
    }

    fn expr(names: ProgramView<'_>, process: ProcId, e: &Expr) -> String {
        let sub = |e| expr(names, process, e);
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => b.to_string(),
            ExprKind::Lit(Lit::Int(i)) => i.to_string(),
            ExprKind::Lit(Lit::Hex(h)) => format!("{h:#x}"),
            ExprKind::Var(v) => names.var(process, *v).to_owned(),
            ExprKind::Unary { op, operand } => format!(
                "{}{}",
                match op {
                    UnaryOp::Not => "!",
                    UnaryOp::Neg => "-",
                    UnaryOp::BitNot => "~",
                },
                sub(operand)
            ),
            ExprKind::Binary { op, lhs, rhs } => format!(
                "({} {} {})",
                sub(lhs),
                match op {
                    BinaryOp::And => "&&",
                    BinaryOp::Or => "||",
                    BinaryOp::Lt => "<",
                    BinaryOp::Eq => "==",
                    other => panic!("no printer for {other:?} in these tests"),
                },
                sub(rhs)
            ),
            other => panic!("no printer for {other:?} in these tests"),
        }
    }

    fn step(names: ProgramView<'_>, process: ProcId, s: &Step) -> String {
        let Step::Event(event) = s else {
            return "hang".to_owned();
        };
        match event {
            Event::Comp {
                event, carriers, ..
            } => {
                let name = &names.program.events[*event].name;
                if carriers.is_empty() {
                    name.clone()
                } else {
                    let carriers: Vec<&str> =
                        carriers.iter().map(|c| names.var(process, *c)).collect();
                    format!("{name}.{}", carriers.join("."))
                }
            }
            Event::Comm(Comm::Recv { chan, binder, .. }) => {
                let binder = &names.program.processes[process].locals[*binder].name;
                format!("{}?{binder}", names.chan(*chan))
            }
            Event::Comm(Comm::Send {
                chan,
                expr: payload,
                ..
            }) => format!("{}!{}", names.chan(*chan), expr(names, process, payload)),
            Event::Irq { irq, kind } => match kind {
                IrqKind::Await => format!("irq?{irq}"),
                IrqKind::Ack => format!("irq!{irq}"),
            },
        }
    }

    fn e(src: usize, guard: &str, evt: &str, target: usize) -> Shape {
        (src, guard.to_string(), evt.to_string(), target)
    }

    // ── Lean's three `decide` examples ─────────────────────────────────

    #[test]
    fn two_event_loop() {
        // μX. c?x → a → X
        let (g, shapes) = graph(
            "proc Notified() { Loop(); }\nproc Loop() { c?x -> a -> Loop(); }",
            "Notified",
        );
        assert_eq!(shapes, [e(0, "", "c?x", 2), e(2, "", "a", 0)]);
        assert_eq!(g.init, LocationId(0));
        assert!(g.exits.contains(&LocationId(1)));
    }

    #[test]
    fn tail_reference_after_a_sequence_joins_the_head() {
        // μX. a → (b → Skip ; X) flattens as μX. a → b → X
        let (_, shapes) = graph(
            "proc Notified() { Loop(); }\nproc Loop() { a -> b -> Skip; Loop(); }",
            "Notified",
        );
        assert_eq!(shapes, [e(0, "", "a", 2), e(2, "", "b", 0)]);
    }

    #[test]
    fn diode_body() {
        let src = "proc Notified() { o2d?pkt -> Drain(pkt); Notified(); }\n\
                   proc Drain(pkt: uint8) {\n\
                       [hm && !full] fwd -> d2i!pkt -> next -> Drain(pkt)\n\
                    [] [hm && full] drop -> Skip\n\
                    default Skip;\n\
                   }";
        let (g, shapes) = graph(src, "Notified");
        assert_eq!(
            shapes,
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

    #[test]
    fn edges_record_the_process_they_were_written_in() {
        let rast = project(
            "proc Notified() { o2d?pkt -> Drain(pkt); Notified(); }\n\
             proc Drain(pkt: uint8) { d2i!pkt -> Skip; }",
        );
        let program = &rast.programs[ProgId::new(0)];
        let g = to_ccfg(program, ProcId::new(0));
        let written_in: Vec<&str> = g
            .edges
            .iter()
            .map(|e| program.processes[e.process].name.as_str())
            .collect();
        assert_eq!(written_in, ["Notified", "Drain"]);
    }

    // ── The other equations ────────────────────────────────────────────

    #[test]
    fn guarded_skip_is_a_guarded_silent_edge_to_the_exit() {
        let (_, shapes) = graph("proc Notified() { a -> Skip; [b] Skip; }", "Notified");
        // `a → Skip ; [b] Skip`: `a` to a fresh location, then the guarded exit.
        assert_eq!(shapes, [e(0, "", "a", 2), e(2, "b", "", 1)]);
    }

    #[test]
    fn entry_self_reference_ends_the_invocation() {
        let (_, shapes) = graph("proc Notified() { c?x -> Notified(); }", "Notified");
        assert_eq!(shapes, [e(0, "", "c?x", 1)]);
        let (_, shapes) = graph(
            "proc Notified() { c?x -> a -> Skip; Notified(); }",
            "Notified",
        );
        assert_eq!(shapes, [e(0, "", "c?x", 2), e(2, "", "a", 1)]);
    }

    #[test]
    fn guarded_first_reference_checks_the_guard_once() {
        // `[b] μX. P`: a guarded silent edge to a fresh head, the loop unguarded.
        let (g, shapes) = graph(
            "proc Notified() { [b] Loop(); }\nproc Loop() { a -> Loop(); }",
            "Notified",
        );
        assert_eq!(shapes, [e(0, "b", "", 2), e(2, "", "a", 2)]);
        assert_eq!(g.names[&LocationId(2)], "Loop");
    }

    #[test]
    fn a_helper_referenced_twice_is_flattened_twice() {
        let (_, shapes) = graph(
            "proc Notified() { a -> Step(); b -> Step(); }\nproc Step() { s -> Skip; }",
            "Notified",
        );
        assert_eq!(
            shapes,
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
        let (g, shapes) = graph("proc Notified() { a -> Div; }", "Notified");
        assert_eq!(
            shapes,
            [e(0, "", "a", 2), e(2, "", "hang", 3), e(3, "", "hang", 3)]
        );
        assert_eq!(g.names[&LocationId(3)], "hang");
    }

    #[test]
    fn declarations_are_skip_like() {
        let (_, shapes) = graph("proc Notified() { n: int; a -> Skip; m: int; }", "Notified");
        assert_eq!(shapes, [e(0, "", "a", 1)]);
    }

    #[test]
    fn default_after_an_unguarded_branch_is_never_taken() {
        let (_, shapes) = graph(
            "proc Notified() { a -> Skip [] [b] s -> Skip default d -> Skip; }",
            "Notified",
        );
        assert_eq!(
            shapes,
            [
                e(0, "", "a", 1),
                e(0, "b", "s", 1),
                e(0, "!(true || ((b && true) || false))", "d", 1)
            ]
        );
    }

    // ── Entry points and real fixtures ─────────────────────────────────

    #[test]
    fn flatten_pd_gives_one_graph_per_entry_point() {
        let rast = project(
            "@bind(microkit.init)\nproc Init() { ball!0 -> Skip; }\n\
             @bind(microkit.notified)\nproc Notified() { ball?x -> Notified(); }",
        );
        let program = &rast.programs[ProgId::new(0)];
        let orch = flatten_pd(&rast, program).unwrap();
        assert_eq!(shapes(&rast, program, &orch.init), [e(0, "", "ball!0", 1)]);
        assert_eq!(
            shapes(&rast, program, &orch.notified),
            [e(0, "", "ball?x", 1)]
        );
        assert_eq!(orch.init.names[&LocationId(0)], "Init");
    }

    #[test]
    fn flatten_skips_pds_without_a_program() {
        let (rast, _) = built("ProtectionDomain mapping_only(50);", &[]).expect("builds");
        assert!(flatten(&rast).unwrap().is_empty());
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
        for demo in ["pingpong", "datadiode"] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("demo")
                .join(demo);
            let (fiducia, foreign) = parse(&dir).expect("demo parses");
            let front = front_end(&fiducia, &foreign).expect("demo checks");
            let orchestrations = flatten(&front.rast).expect("demo flattens");
            assert!(!orchestrations.is_empty(), "{demo}");
            for orch in orchestrations {
                let pd = &orch.pd_name;
                assert_closed(&orch.init);
                assert_closed(&orch.notified);
                assert!(
                    orch.notified.edges.iter().any(|e| e.target == EXIT),
                    "{pd}: notified never reaches the exit"
                );
            }
        }
    }
}
