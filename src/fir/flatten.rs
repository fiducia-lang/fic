//! `Process → Ccfg` flattening — the lowering pass that populates the
//! typed core IR in [`super::ccfg`].
//!
//! Closely mirrors [`crate::uppaal::lower`]'s `TemplateBuilder::walk`
//! algorithm (guard fusion, default-guard synthesis for `Choice`, `Div`
//! handling, `ProcessRef` back-edges), with two deliberate divergences:
//!
//! - Each entry point gets its own independent [`Ccfg`], discovered by
//!   walking only from its own bound process — not one shared graph for
//!   the whole PD with an explicit `init → notified` fallthrough edge.
//!   Re-entrancy/invocation-count is Microkit's scheduling concern, not
//!   something this IR encodes structurally.
//! - Guards stay real [`Expr`] trees. Combining two guards synthesizes a
//!   new `Expr::Binary(BinaryOp::And, ...)` node (span = the union of the
//!   two operand spans); `Choice`'s default-guard case synthesizes a
//!   `Unary::Not` over a left-folded `Binary::Or` chain, or a bare
//!   `Lit::Bool(false)` (span `0..0`) when any branch is unguarded (an
//!   unguarded branch is always enabled, making the default unreachable).

use std::collections::HashMap;
use std::ops::Range;

use anyhow::Result;

use crate::ast::{
    BinaryOp, Event, Expr, ExprKind, Fiducia, Lit, Process, ProcessDecl, Program, UnaryOp,
};
use crate::platform::microkit::EntryPoints;

use super::ccfg::{Ccfg, Location, LocationId, Orchestration, Transition};

/// Flatten every protection domain with a program into an
/// [`Orchestration`]. PDs without a matching [`crate::ast::PdProgram`]
/// (pure-mapping PDs) are skipped — there is nothing to bind entry points
/// to, and `Orchestration` has no stub/empty case (unlike
/// [`crate::uppaal::lower`]'s Init-only stub template) since both `init`
/// and `notified` are non-optional.
///
/// # Errors
///
/// If any PD with a program does not bind both mandatory Microkit entry
/// points (`microkit.init`, `microkit.notified`).
pub fn flatten(fiducia: &Fiducia) -> Result<Vec<Orchestration>> {
    let mut out = Vec::new();
    for pd in &fiducia.system.protection_domains {
        if let Some(p) = fiducia.programs.iter().find(|p| p.pd_name == pd.name) {
            out.push(flatten_pd(&pd.name, &p.program)?);
        }
    }
    Ok(out)
}

/// Flatten one protection domain's program into its [`Orchestration`].
///
/// # Errors
///
/// If `program` does not bind both mandatory Microkit entry points
/// (`microkit.init`, `microkit.notified`).
pub fn flatten_pd(pd_name: &str, program: &Program) -> Result<Orchestration> {
    let entries = EntryPoints::resolve(pd_name, program)?;
    let by_name: HashMap<&str, &ProcessDecl> = program
        .processes
        .iter()
        .map(|p| (p.name.as_str(), p))
        .collect();

    let init = flatten_entry(entries.init, &by_name);
    let notified = flatten_entry(entries.notified, &by_name);

    Ok(Orchestration {
        pd_name: pd_name.to_string(),
        init,
        notified,
    })
}

/// Flatten one entry point's bound process (plus any non-bound helper
/// processes it reaches via `ProcessRef`, discovered lazily) into a
/// [`Ccfg`].
fn flatten_entry(entry: &ProcessDecl, by_name: &HashMap<&str, &ProcessDecl>) -> Ccfg {
    let mut builder = FlattenBuilder {
        by_name,
        locations: Vec::new(),
        transitions: Vec::new(),
        process_heads: HashMap::new(),
        div_loc: None,
    };
    let head = builder.fresh_location(entry.name.clone());
    builder.process_heads.insert(entry.name.clone(), head);
    builder.walk(head, &entry.body, None);

    Ccfg {
        locations: builder.locations,
        initial: Some(head),
        transitions: builder.transitions,
        process_heads: builder.process_heads,
    }
}

/// Outcome of walking a sub-process from a given location. Mirrors
/// [`crate::uppaal::lower`]'s `WalkResult` exactly — same three shapes,
/// same reason for each.
#[derive(Debug, Clone, Copy)]
enum WalkResult {
    /// Walk fell through to a tail location (e.g. after a `Prefix`, or a
    /// `Skip` that just stays at the current location).
    Ended(LocationId),
    /// Walk transferred control via a `ProcessRef` — no continuation in
    /// the local sub-graph.
    Returned,
    /// Walk entered a `Div` divergence loop — no continuation.
    Diverged,
}

/// Builder threading locations/transitions while walking one entry
/// point's process tree. The `Ccfg`-flavoured analogue of
/// [`crate::uppaal::lower`]'s `TemplateBuilder`.
struct FlattenBuilder<'a> {
    /// Every named process in the owning program, for resolving
    /// `ProcessRef` targets not yet reached.
    by_name: &'a HashMap<&'a str, &'a ProcessDecl>,
    locations: Vec<Location>,
    transitions: Vec<Transition>,
    process_heads: HashMap<String, LocationId>,
    div_loc: Option<LocationId>,
}

impl FlattenBuilder<'_> {
    /// Reserve a fresh location and return its id.
    fn fresh_location(&mut self, name: String) -> LocationId {
        let id = LocationId(self.locations.len());
        self.locations.push(Location { id, name });
        id
    }

    /// Lazily create the (single) `Div` location for this graph, with
    /// its self-loop transition, and return its id.
    fn ensure_div(&mut self) -> LocationId {
        if let Some(id) = self.div_loc {
            return id;
        }
        let id = self.fresh_location("Div".to_string());
        self.transitions.push(Transition {
            source: id,
            target: id,
            guard: None,
            comm: None,
            comp: None,
        });
        self.div_loc = Some(id);
        id
    }

    /// Walk one process expression, threading a "current location" and
    /// an optional pending guard onto the next emitted transition.
    fn walk(&mut self, current: LocationId, p: &Process, pending: Option<Expr>) -> WalkResult {
        match p {
            Process::Skip => WalkResult::Ended(current),
            Process::Div => {
                let div = self.ensure_div();
                self.transitions.push(Transition {
                    source: current,
                    target: div,
                    guard: pending,
                    comm: None,
                    comp: None,
                });
                WalkResult::Diverged
            }
            Process::Prefix(event, rest) => {
                let next = self.fresh_location(format!("L{}", self.locations.len()));
                let (comm, comp) = split_event(event);
                self.transitions.push(Transition {
                    source: current,
                    target: next,
                    guard: pending,
                    comm,
                    comp,
                });
                self.walk(next, rest, None)
            }
            Process::Seq(parts) => {
                let mut cur = current;
                let mut pending = pending;
                for piece in parts {
                    match self.walk(cur, piece, pending.take()) {
                        WalkResult::Ended(next) => cur = next,
                        non_falling => return non_falling,
                    }
                }
                WalkResult::Ended(cur)
            }
            Process::ProcessRef { name, .. } => {
                if let Some(&head) = self.process_heads.get(name.as_str()) {
                    self.transitions.push(Transition {
                        source: current,
                        target: head,
                        guard: pending,
                        comm: None,
                        comp: None,
                    });
                    return WalkResult::Returned;
                }
                if let Some(&decl) = self.by_name.get(name.as_str()) {
                    // Register the head before recursing — this is what
                    // turns self-/mutual-recursion into a back-edge
                    // instead of infinite re-walking.
                    let head = self.fresh_location(name.clone());
                    self.process_heads.insert(name.clone(), head);
                    self.transitions.push(Transition {
                        source: current,
                        target: head,
                        guard: pending,
                        comm: None,
                        comp: None,
                    });
                    self.walk(head, &decl.body, None);
                    WalkResult::Returned
                } else {
                    // Unknown process name — shouldn't happen post
                    // name-resolution, but emit a divergence so the
                    // graph is still well-formed.
                    let div = self.ensure_div();
                    self.transitions.push(Transition {
                        source: current,
                        target: div,
                        guard: pending,
                        comm: None,
                        comp: None,
                    });
                    WalkResult::Diverged
                }
            }
            Process::Choice { branches, default } => {
                for b in branches {
                    self.walk(current, b, pending.clone());
                }
                if let Some(d) = default {
                    let neg = default_guard(branches);
                    let combined = combine_guards(pending.clone(), neg);
                    self.walk(current, d, combined);
                }
                // Branches generally end via ProcessRef back to a head
                // location, or via Skip on a dead-end leaf. There is no
                // single "post-Choice" location to fall through to.
                WalkResult::Returned
            }
            Process::Guard(expr, inner) => {
                let combined = combine_guards(pending, Some(expr.clone()));
                self.walk(current, inner, combined)
            }
            Process::Decl(_) => {
                // Variable declarations have no control-flow impact.
                // Ccfg has no field for hoisted declarations (unlike
                // uppaal::ir::Template::declarations) — out of scope for
                // a control-flow-only pass.
                WalkResult::Ended(current)
            }
        }
    }
}

/// Split one event use-site into `(comm, comp)`: `CMEvent`/`IEVENT`
/// (channel/IRQ) go to `comm`; `CPEvent` (computation) goes to `comp`.
fn split_event(event: &Event) -> (Option<Event>, Option<Event>) {
    match event {
        Event::CMEvent { .. } | Event::IEVENT { .. } => (Some(event.clone()), None),
        Event::CPEvent { .. } => (None, Some(event.clone())),
    }
}

/// Combine two optional guards with logical AND, synthesizing a
/// `Binary(And, ...)` node when both are present.
fn combine_guards(a: Option<Expr>, b: Option<Expr>) -> Option<Expr> {
    match (a, b) {
        (None, None) => None,
        (Some(x), None) | (None, Some(x)) => Some(x),
        (Some(a), Some(b)) => {
            let span = span_union(&a.span, &b.span);
            Some(Expr {
                kind: ExprKind::Binary {
                    op: BinaryOp::And,
                    lhs: Box::new(a),
                    rhs: Box::new(b),
                },
                span,
            })
        }
    }
}

/// Compute the "default" guard for a `Choice`: the negation of the
/// disjunction of each branch's head guard. `None` if there are no
/// branches (trivial `true`), or a synthesized `Lit::Bool(false)` if any
/// branch has no head guard (an unguarded branch is always enabled,
/// making the default unreachable).
fn default_guard(branches: &[Process]) -> Option<Expr> {
    let mut guards: Vec<Expr> = Vec::new();
    for b in branches {
        match head_guard(b) {
            Some(g) => guards.push(g),
            None => {
                return Some(Expr {
                    kind: ExprKind::Lit(Lit::Bool(false)),
                    span: 0..0,
                })
            }
        }
    }
    if guards.is_empty() {
        return None;
    }
    let mut iter = guards.into_iter();
    let first = iter.next().expect("checked non-empty above");
    let disjunction = iter.fold(first, |acc, g| {
        let span = span_union(&acc.span, &g.span);
        Expr {
            kind: ExprKind::Binary {
                op: BinaryOp::Or,
                lhs: Box::new(acc),
                rhs: Box::new(g),
            },
            span,
        }
    });
    let span = disjunction.span.clone();
    Some(Expr {
        kind: ExprKind::Unary {
            op: UnaryOp::Not,
            operand: Box::new(disjunction),
        },
        span,
    })
}

/// Extract the head guard of a process (the guard that gates entering
/// it), or `None` if the process is unguarded at its head.
fn head_guard(p: &Process) -> Option<Expr> {
    match p {
        Process::Guard(expr, _) => Some(expr.clone()),
        _ => None,
    }
}

/// The smallest span covering both `a` and `b`.
fn span_union(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    a.start.min(b.start)..a.end.max(b.end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{CommKind, PdProgram};
    use crate::parser::{parse_program, parse_system};

    /// Build a `Fiducia` from an inline `.fis` and `(pd, .fi)` sources
    /// (mirrors `platform::microkit::tests::project`).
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

    /// Flatten the named process from an inline `.fi` source, without
    /// going through `EntryPoints`/`@bind` — for tests that only care
    /// about one process's shape in isolation.
    fn flatten_process(src: &str, name: &str) -> Ccfg {
        let program = parse_program(src).expect("fi parses");
        let by_name: HashMap<&str, &ProcessDecl> = program
            .processes
            .iter()
            .map(|p| (p.name.as_str(), p))
            .collect();
        flatten_entry(by_name[name], &by_name)
    }

    #[test]
    fn linear_prefix_chain() {
        let ccfg = flatten_process("proc P() { c?x -> c!1 -> Skip; }", "P");
        assert_eq!(ccfg.locations.len(), 3);
        assert_eq!(ccfg.transitions.len(), 2);
        assert!(ccfg.transitions[0].guard.is_none());
        assert!(matches!(
            ccfg.transitions[0].comm,
            Some(Event::CMEvent {
                kind: CommKind::Recv { .. },
                ..
            })
        ));
        assert!(ccfg.transitions[0].comp.is_none());
        assert!(matches!(
            ccfg.transitions[1].comm,
            Some(Event::CMEvent {
                kind: CommKind::Send { .. },
                ..
            })
        ));
    }

    #[test]
    fn guard_fuses_onto_next_step() {
        let ccfg = flatten_process("proc P() { [b] c?x -> Skip; }", "P");
        assert_eq!(ccfg.transitions.len(), 1);
        assert!(ccfg.transitions[0].guard.is_some());
        assert!(ccfg.transitions[0].comm.is_some());
    }

    #[test]
    fn choice_default_unreachable_when_a_branch_is_unguarded() {
        let ccfg = flatten_process(
            "proc P() { step1 -> Skip [] [guarded] step2 -> Skip default step3 -> Skip; }",
            "P",
        );
        // The transition into the default arm's step3: last transition pushed.
        let default_transition = ccfg.transitions.last().expect("has transitions");
        match &default_transition.guard {
            Some(Expr {
                kind: ExprKind::Lit(Lit::Bool(false)),
                ..
            }) => {}
            other => panic!("expected synthesized `false` guard, got {other:?}"),
        }
    }

    #[test]
    fn choice_default_negates_disjunction_when_all_branches_guarded() {
        let ccfg = flatten_process(
            "proc P() { [g1] step1 -> Skip [] [g2] step2 -> Skip default step3 -> Skip; }",
            "P",
        );
        let default_transition = ccfg.transitions.last().expect("has transitions");
        match &default_transition.guard {
            Some(Expr {
                kind:
                    ExprKind::Unary {
                        op: UnaryOp::Not,
                        operand,
                    },
                ..
            }) => {
                assert!(matches!(
                    operand.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Or,
                        ..
                    }
                ));
            }
            other => panic!("expected synthesized `!(g1 || g2)` guard, got {other:?}"),
        }
    }

    #[test]
    fn self_recursive_process_ref_terminates_and_backs_edges_to_head() {
        let ccfg = flatten_process("proc Notified() { c?x -> Notified(); }", "Notified");
        // Head + one intermediate step — the recursive call does not
        // create a third location.
        assert_eq!(ccfg.locations.len(), 2);
        assert_eq!(ccfg.transitions.len(), 2);
        assert_eq!(ccfg.transitions[1].target, ccfg.initial.unwrap());
    }

    #[test]
    fn div_shares_one_location_across_uses() {
        let ccfg = flatten_process(
            "proc P() { step1 -> Div [] step2 -> Div default Div; }",
            "P",
        );
        let div_targets: Vec<LocationId> = ccfg
            .transitions
            .iter()
            .filter(|t| t.source == t.target)
            .map(|t| t.target)
            .collect();
        assert_eq!(div_targets.len(), 1, "exactly one Div self-loop location");
    }

    const PINGPONG_FIS: &str = "ProtectionDomain ping(100);\n\
                                 ProtectionDomain pong(101);\n\
                                 Chan ball = ping <-> pong;\n\
                                 System = ping ||| pong;";

    const PINGPONG_PING: &str = "rounds: int;\n\
                                  evt say_ping: rounds = rounds;\n\
                                  evt tally: rounds = rounds + 1;\n\
                                  @bind(microkit.init)\n\
                                  proc Init() { ball!0 -> Skip; }\n\
                                  @bind(microkit.notified)\n\
                                  proc Notified() {\n\
                                      ball?x -> say_ping -> tally -> Skip;\n\
                                      [rounds < 5] ball!0 -> Notified()\n\
                                   default Skip;\n\
                                  }";

    #[test]
    fn flatten_pd_produces_independent_init_and_notified_graphs() {
        let f = project(PINGPONG_FIS, &[("ping", PINGPONG_PING)]);
        let orch = flatten_pd("ping", &f.programs[0].program).expect("flattens");
        assert_eq!(orch.pd_name, "ping");
        // Init is just `ball!0 -> Skip` — two locations, one transition.
        assert_eq!(orch.init.locations.len(), 2);
        assert_eq!(orch.init.transitions.len(), 1);
        // Notified has more structure: the prefix chain plus the guarded
        // self-recursive Choice with a default.
        assert!(orch.notified.locations.len() > 2);
        assert!(orch.notified.process_heads.contains_key("Notified"));
    }

    #[test]
    fn flatten_skips_pds_without_a_program() {
        let fis = "ProtectionDomain mapping_only(50);";
        let f = project(fis, &[]);
        let orchs = flatten(&f).expect("flattens");
        assert!(orchs.is_empty());
    }

    #[test]
    fn flatten_pd_survives_the_real_pingpong_fixture() {
        let src = include_str!("../../demo/pingpong/ping.fi");
        let program = parse_program(src).expect("real pingpong ping.fi parses");
        let orch = flatten_pd("ping", &program).expect("flattens");
        assert!(!orch.init.locations.is_empty());
        assert!(orch.notified.locations.len() > 2);
        assert!(orch.notified.transitions.len() > 2);
    }
}
