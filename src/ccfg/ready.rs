//! What a `c.ready` in a guard promises, read off a graph.
//!
//! Only its receiver empties a ring, so a value the receiver has seen stays
//! until it takes it. A receive on ring `c` under a guard with `c.ready`
//! therefore cannot wait, and nor can the receives that follow it, one
//! after another, on the other rings that guard names. Off the head such a
//! receive is a *take*: [`mark`] records it on its edge, `Edge::blocks` is
//! false for it, and so every reader of the graph runs it as a step and
//! none parks there.
//!
//! One test promises one value. A chain spends a ring when it takes from
//! it, so a second receive on that ring is a wait again: a test that
//! promised it twice would let the PD wait off its head.
//!
//! A chain is receives only: each later one is the only edge out of its
//! location, which only the receive before it enters, so the promise holds
//! on every path there. A guarded call to a helper that receives
//! (`[c.ready] Take()`) puts the guard on a silent edge and is not a chain;
//! the receive is written in the branch.
//!
//! At the head the first receive of a chain is the wait itself (a *join*,
//! `wfcheck/recv_head.rs`), and the ones after it are takes.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::BinaryOp;
use crate::base::ChanId;
use crate::tast::{Comm, Event, Expr, ExprKind};

use super::graph::{Ccfg, Edge, Label};

/// `g`'s conjuncts, in written order.
fn conjuncts(g: &Expr) -> Vec<&Expr> {
    match &g.kind {
        ExprKind::Binary {
            op: BinaryOp::And,
            lhs,
            rhs,
        } => {
            let mut all = conjuncts(lhs);
            all.extend(conjuncts(rhs));
            all
        }
        _ => vec![g],
    }
}

/// The rings `g` promises: those whose `c.ready` is one of its conjuncts,
/// in written order, each once.
#[must_use]
pub fn promised(g: &Expr) -> Vec<ChanId> {
    let mut rings = Vec::new();
    for conjunct in conjuncts(g) {
        if let ExprKind::Ready(c) = conjunct.kind {
            if !rings.contains(&c) {
                rings.push(c);
            }
        }
    }
    rings
}

/// The rings of `g` when it is nothing but `c.ready`s joined by `&&`, in
/// written order, each once: the order the C tests them in.
#[must_use]
pub fn join(g: &Expr) -> Option<Vec<ChanId>> {
    conjuncts(g)
        .iter()
        .all(|c| matches!(c.kind, ExprKind::Ready(_)))
        .then(|| promised(g))
}

/// The rings whose `c.ready` `e` reads anywhere, into `out`.
pub fn reads(e: &Expr, out: &mut BTreeSet<ChanId>) {
    match &e.kind {
        ExprKind::Ready(c) => {
            out.insert(*c);
        }
        ExprKind::Call(call) => call.args.iter().for_each(|a| reads(a, out)),
        ExprKind::Cast { expr, .. } => reads(expr, out),
        ExprKind::Unary { operand, .. } => reads(operand, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            reads(lhs, out);
            reads(rhs, out);
        }
        ExprKind::Field { base, .. } => reads(base, out),
        ExprKind::Lit(_)
        | ExprKind::Var(_)
        | ExprKind::Vaddr(_)
        | ExprKind::Paddr(_)
        | ExprKind::Sizeof { .. } => {}
    }
}

/// The channel `edge` receives on, if it receives on one.
#[must_use]
pub fn received(edge: &Edge) -> Option<ChanId> {
    match &edge.label {
        Some(Label::Event(Event::Comm(Comm::Recv { chan, .. }))) => Some(*chan),
        _ => None,
    }
}

/// What each receive of a chain leaves promised, by the edge's index: the
/// rings its test named, less those taken up to and including it. A
/// receive under a guard that names its own ring starts a chain; the one
/// receive out of a location that only a chain's receive enters, on a ring
/// still promised, continues it.
#[must_use]
pub fn chains(ccfg: &Ccfg) -> BTreeMap<usize, BTreeSet<ChanId>> {
    let mut left: BTreeMap<usize, BTreeSet<ChanId>> = BTreeMap::new();
    for (i, edge) in ccfg.edges.iter().enumerate() {
        let (Some(c), Some(g)) = (received(edge), &edge.guard) else {
            continue;
        };
        let mut rings: BTreeSet<ChanId> = promised(g).into_iter().collect();
        if rings.remove(&c) {
            left.insert(i, rings);
        }
    }
    loop {
        let mut grown = false;
        for (i, edge) in ccfg.edges.iter().enumerate() {
            if left.contains_key(&i) || edge.guard.is_some() || edge.src == ccfg.init {
                continue;
            }
            let Some(c) = received(edge) else {
                continue;
            };
            if ccfg.out_edges(edge.src).count() != 1 {
                continue;
            }
            let mut into = ccfg
                .edges
                .iter()
                .enumerate()
                .filter(|(_, e)| e.target == edge.src);
            let (Some((before, _)), None) = (into.next(), into.next()) else {
                continue;
            };
            let Some(mut rings) = left.get(&before).cloned() else {
                continue;
            };
            if rings.remove(&c) {
                left.insert(i, rings);
                grown = true;
            }
        }
        if !grown {
            return left;
        }
    }
}

/// Mark the takes of `ccfg`, the graph of `notified`: every receive of a
/// chain but one at the head, where the PD waits.
pub(super) fn mark(ccfg: &mut Ccfg) {
    let init = ccfg.init;
    for i in chains(ccfg).into_keys() {
        let edge = &mut ccfg.edges[i];
        edge.take = edge.src != init;
    }
}

#[cfg(test)]
mod tests {
    use super::{chains, join, promised};

    use crate::base::{Idx, PdId};
    use crate::ccfg::build;
    use crate::ccfg::graph::Ccfg;
    use crate::tast::env::built;

    const FIS: &str = "
        MemoryRegion ra(0x1000);
        MemoryRegion rb(0x1000);
        ProtectionDomain tx(100);
        ProtectionDomain rx(101);
        Chan a = tx --> rx via ra<uint8>;
        Chan b = tx --> rx via rb<uint8>;
        System = tx ||| rx;
    ";

    const TX: &str = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";

    /// The notified graph of `rx`, whose `Notified` and helpers are `fi`.
    fn notified(fi: &str) -> Ccfg {
        let rx = format!("evt e: {{}}\n@bind(microkit.init)\nproc Init() {{ Skip; }}\n{fi}");
        let (tast, _) = built(FIS, &[("tx", TX), ("rx", &rx)]).expect("builds");
        let system = build(&tast).expect("builds the graphs");
        system.programs[PdId::new(1)].notified.clone()
    }

    /// The receives of `ccfg` in edge order: whether each is a take.
    fn takes(ccfg: &Ccfg) -> Vec<bool> {
        ccfg.edges
            .iter()
            .filter(|e| super::received(e).is_some())
            .map(|e| e.take)
            .collect()
    }

    #[test]
    fn a_receive_under_its_own_rings_ready_is_a_take_off_the_head() {
        let ccfg = notified(
            "@bind(microkit.notified)
             proc Notified() { a?x -> Have(); }
             proc Have() { [b.ready] b?y -> Notified() [] [!b.ready] e -> Notified(); }",
        );
        assert_eq!(takes(&ccfg), [false, true]);
        assert_eq!(ccfg.edges.iter().filter(|e| e.blocks()).count(), 1);
    }

    #[test]
    fn a_joins_first_receive_waits_and_the_rest_are_takes() {
        let ccfg = notified(
            "@bind(microkit.notified)
             proc Notified() { [a.ready && b.ready] a?x -> b?y -> Notified(); }",
        );
        assert_eq!(takes(&ccfg), [false, true]);
        let head = ccfg.out_edges(ccfg.init).next().unwrap();
        let g = head.guard.as_ref().unwrap();
        assert_eq!(join(g), Some(promised(g)));
        assert_eq!(promised(g).len(), 2);
    }

    /// One test promises one value: the second receive on `b` waits.
    #[test]
    fn a_ring_is_promised_once() {
        let ccfg = notified(
            "@bind(microkit.notified)
             proc Notified() { a?x -> Two(); }
             proc Two() { [b.ready] b?y -> b?z -> Notified() [] [!b.ready] e -> Notified(); }",
        );
        assert_eq!(takes(&ccfg), [false, true, false]);
    }

    /// A ring the test did not name, a receive after another step, and a
    /// guard on another ring promise nothing.
    #[test]
    fn nothing_else_is_a_take() {
        let unnamed = notified(
            "@bind(microkit.notified)
             proc Notified() { [a.ready] a?x -> b?y -> Notified(); }",
        );
        assert_eq!(takes(&unnamed), [false, false]);
        let after_a_step = notified(
            "@bind(microkit.notified)
             proc Notified() { [a.ready && b.ready] a?x -> e -> b?y -> Notified(); }",
        );
        assert_eq!(takes(&after_a_step), [false, false]);
        let other_ring = notified(
            "@bind(microkit.notified)
             proc Notified() { a?x -> Other(); }
             proc Other() { [a.ready] b?y -> Notified() [] [!a.ready] e -> Notified(); }",
        );
        assert_eq!(takes(&other_ring), [false, false]);
        assert!(chains(&other_ring).is_empty());
    }
}
