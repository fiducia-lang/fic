//! The guard expressions a choice's lowering and its well-formedness check
//! share: a choice tree's branches with their firing conditions under
//! `WellFormed.lean`'s ⊤-guard convention (`branchesOf`), and the
//! constructors that build a `bool` [`Expr`] from them.

use std::ops::Range;

use crate::ast::{BinaryOp, Lit, PrimitiveType};
use crate::tast::{Expr, ExprKind, Proc, Ty};

/// The branches of a choice tree with their firing conditions under the
/// ⊤-guard convention (`branchesOf`): an unguarded leaf is `[⊤]`-guarded,
/// nested guards conjoin, a nested plain choice flattens.
pub(crate) fn branches_of(branches: &[Proc]) -> Vec<(Expr, &Proc)> {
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
            leaf => out.push((lit(true), leaf)),
        }
    }
    let mut out = Vec::new();
    for branch in branches {
        go(branch, &mut out);
    }
    out
}

pub(crate) const BOOL: Ty = Ty::Prim(PrimitiveType::Bool);

pub(crate) fn lit(b: bool) -> Expr {
    Expr {
        kind: ExprKind::Lit(Lit::Bool(b)),
        ty: BOOL,
        span: 0..0,
    }
}

pub(crate) fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
    let span = span_union(&lhs.span, &rhs.span);
    Expr {
        kind: ExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        ty: BOOL,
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
