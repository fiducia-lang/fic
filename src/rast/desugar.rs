//! `default` is sugar: `ρ₁ [] … [] ρₙ default ρ` is the plain choice
//! `ρ₁ [] … [] ρₙ [] [¬(b₁ ∨ … ∨ bₙ)] ρ`, the `bᵢ` the branches' firing
//! conditions under the ⊤-guard convention (`WellFormed.lean`'s
//! `branchesOf`: an unguarded branch is `[⊤]`, nested guards conjoin, a
//! nested choice flattens). Resolution desugars it, so no layer after
//! `rast` has a `default`: the Ccfg's lowering and the well-formedness
//! checks see one kind of choice, every branch of which a guard decides.
//!
//! The negation is built as the Ccfg's lowering built it (`defaultGuard`:
//! `Not(foldr Or ⊥)` over `gᵢ ∧ ⊤`), so the lowered graph does not change.

use std::collections::HashSet;
use std::ops::Range;

use crate::ast::{BinaryOp, Lit, UnaryOp};
use crate::base::ChanId;

use super::body::{Comm, Event, Proc};
use super::expr::{Expr, ExprKind};

/// Beside a `default`, a branch that begins with a receive on a `buffered`
/// channel fires on `ready(c)`, so the `default`, `¬ready(c) ∧ …`, runs only
/// when the ring is empty.
pub(super) fn ready_guarded(term: Proc, buffered: &HashSet<ChanId>) -> Proc {
    match term {
        Proc::Choice(branches) => Proc::Choice(
            branches
                .into_iter()
                .map(|b| ready_guarded(b, buffered))
                .collect(),
        ),
        Proc::Guard(g, inner) => Proc::Guard(g, Box::new(ready_guarded(*inner, buffered))),
        term => match buffered_receive(&term, buffered) {
            Some((chan, span)) => Proc::Guard(
                Expr {
                    kind: ExprKind::Ready(chan),
                    span,
                },
                Box::new(term),
            ),
            None => term,
        },
    }
}

/// The buffered channel `term` first receives on, and where.
fn buffered_receive(term: &Proc, buffered: &HashSet<ChanId>) -> Option<(ChanId, Range<usize>)> {
    match term {
        Proc::Prefix(Event::Comm(Comm::Recv { chan, span, .. }), _) if buffered.contains(chan) => {
            Some((*chan, span.clone()))
        }
        Proc::Seq(items) => items.first().and_then(|p| buffered_receive(p, buffered)),
        _ => None,
    }
}

/// The guard of a `default` arm beside `branches`: `¬(b₁ ∨ … ∨ bₙ)`.
pub(super) fn otherwise(branches: &[Proc]) -> Expr {
    let mut conds = Vec::new();
    for branch in branches {
        conditions(branch, &mut conds);
    }
    let disjunction = conds
        .into_iter()
        .rev()
        .fold(lit(false), |acc, cond| binary(BinaryOp::Or, cond, acc));
    let span = disjunction.span.clone();
    Expr {
        kind: ExprKind::Unary {
            op: UnaryOp::Not,
            operand: Box::new(disjunction),
        },
        span,
    }
}

/// The firing condition of each leaf of `term`'s branch tree.
fn conditions(term: &Proc, out: &mut Vec<Expr>) {
    match term {
        Proc::Guard(guard, inner) => {
            let mut sub = Vec::new();
            conditions(inner, &mut sub);
            out.extend(
                sub.into_iter()
                    .map(|cond| binary(BinaryOp::And, guard.clone(), cond)),
            );
        }
        Proc::Choice(branches) => {
            for branch in branches {
                conditions(branch, out);
            }
        }
        _ => out.push(lit(true)),
    }
}

fn lit(b: bool) -> Expr {
    Expr {
        kind: ExprKind::Lit(Lit::Bool(b)),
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

/// The smallest span covering both; a synthetic `0..0` covers nothing.
fn span_union(a: &Range<usize>, b: &Range<usize>) -> Range<usize> {
    match (a.end == 0, b.end == 0) {
        (true, _) => b.clone(),
        (_, true) => a.clone(),
        _ => a.start.min(b.start)..a.end.max(b.end),
    }
}
