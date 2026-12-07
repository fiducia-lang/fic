//! Where the notified graph takes a message. The kernel invokes `notified`
//! for one message, so:
//!
//! - **Receive-headed** (`recvHeaded`): every edge out of `init` is a
//!   receive (`c?x`) or IRQ await (`irq?N`), unguarded unless it is a join.
//! - **A join** waits for several rings and takes one value from each,
//!   `[a.ready && b.ready] a?x -> b?y -> …`: its guard is the `ready` of
//!   exactly the rings its receives then take, one after another
//!   (`ccfg/ready.rs`'s chain). The PD holds nothing while it waits, and
//!   once the guard holds, no receive of the chain can wait.
//! - **One per channel**: no two head edges wait on one channel, alone or in
//!   a join, or await one IRQ, since which one takes the message is
//!   undecided.
//! - **Only at the head**: no other edge receives or awaits an IRQ, but for
//!   a *take*, a receive off the head whose guard saw its ring ready
//!   (`[c.ready] c?x`). That is a step, not a wait, and `Edge::blocks` is
//!   false for it.
//!
//! A PD then waits only at its head, where nothing but a message enables a
//! branch. Deadlock freedom is proved of such programs, so each finding ends
//! with [`VOIDS`]. A join and a take read a ring in a guard, which the
//! Lean's guards never do: for them deadlock freedom is argued on paper (the
//! book's `checks/carried-cycles.md`), not mechanised.
//!
//! One more finding, [`Graph::stale_call`]: a `c.ready` in the guard of a
//! `Sync` send. The C tests the ring and then waits in the call, while the
//! model decides both in one step, so the model has no run in which the
//! ring fills meanwhile.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{ChannelKind, IrqKind};
use crate::base::{ChanId, ProcId};
use crate::ccfg::graph::{Ccfg, Edge, Label};
use crate::ccfg::ready::{chains, join, reads};
use crate::error::Diagnostic;
use crate::tast::{Comm, Event, Expr};

use super::wellformed::Graph;

/// What a finding costs: the end of each message.
const VOIDS: &str =
    "a program that breaks this rule is outside the deadlock freedom fic guarantees";

/// What a receive takes from: a channel, or an IRQ.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Receive {
    Chan(ChanId),
    Irq(u32),
}

impl Receive {
    /// What `edge` receives from, when it receives or awaits an IRQ.
    fn of(edge: &Edge) -> Option<Receive> {
        match &edge.label {
            Some(Label::Event(event)) => Receive::of_event(event),
            _ => None,
        }
    }

    /// What `event` receives from, when it is a receive or an IRQ await.
    pub(super) fn of_event(event: &Event) -> Option<Receive> {
        match event {
            Event::Comm(Comm::Recv { chan, .. }) => Some(Receive::Chan(*chan)),
            Event::Irq {
                irq,
                kind: IrqKind::Await,
            } => Some(Receive::Irq(*irq)),
            _ => None,
        }
    }
}

impl Graph<'_> {
    /// The head, the out-edges of `init` in `ccfg`, the graph of
    /// `notified`: receive-headed, a guard only on a join, one wait per
    /// channel or IRQ.
    pub(super) fn head(&mut self, notified: ProcId, ccfg: &Ccfg) {
        let head: Vec<(usize, &Edge)> = ccfg
            .edges
            .iter()
            .enumerate()
            .filter(|(_, e)| e.src == ccfg.init)
            .collect();
        let left = chains(ccfg);
        // What each arm waits on; a guard that reads no ring is no join.
        let mut waits: Vec<Vec<Receive>> = Vec::new();
        let mut headed = true;
        for &(i, edge) in &head {
            let Some(on) = Receive::of(edge).filter(|_| edge.blocks()) else {
                headed = false;
                waits.push(Vec::new());
                continue;
            };
            let Some(g) = &edge.guard else {
                waits.push(vec![on]);
                continue;
            };
            let mut read = BTreeSet::new();
            reads(g, &mut read);
            if read.is_empty() {
                headed = false;
                waits.push(vec![on]);
                continue;
            }
            match self.joined(ccfg, &left, i, g) {
                Ok(rings) => waits.push(rings.into_iter().map(Receive::Chan).collect()),
                Err(why) => {
                    self.report(
                        edge.process,
                        g.span.clone(),
                        &format!(
                            "a guarded receive at the notified head is not a join: {why} — a join's \
                             guard is the `ready` of exactly the rings the branch then takes, one \
                             after another (`[a.ready && b.ready] a?x -> b?y -> …`); {VOIDS}"
                        ),
                    );
                    waits.push(vec![on]);
                }
            }
        }
        if !headed {
            let decl = &self.view.body().processes[notified].sig;
            self.found.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with an unguarded receive (`c?x`), a join (`[a.ready && b.ready] a?x -> b?y`) or an IRQ await (`irq?N`) — the kernel invokes it for a message; {VOIDS}",
                    decl.name
                ),
                decl.span.clone(),
                self.file,
            ));
        }
        for (n, &(_, edge)) in head.iter().enumerate() {
            for on in &waits[n] {
                if waits[..n].iter().flatten().any(|w| w == on) {
                    let name = self.receive_name(*on);
                    self.report(
                        edge.process,
                        self.event_span(edge),
                        &format!(
                            "two branches of the notified head receive on `{name}`: which one takes the \
                             message is not decided — receive once, and decide by guards after; {VOIDS}"
                        ),
                    );
                }
            }
        }
    }

    /// The rings of the join that head edge `i` starts under guard `g`, or
    /// why it is none. `left` is `ccfg`'s chains.
    fn joined(
        &self,
        ccfg: &Ccfg,
        left: &BTreeMap<usize, BTreeSet<ChanId>>,
        i: usize,
        g: &Expr,
    ) -> Result<Vec<ChanId>, String> {
        let name = |c: ChanId| self.view.chan(c).name.as_str();
        let Some(rings) = join(g) else {
            return Err("its guard is more than `ready`s joined by `&&`".to_owned());
        };
        let Some(mut rest) = left.get(&i) else {
            return Err("its guard does not test the ring it receives on".to_owned());
        };
        let mut at = i;
        while !rest.is_empty() {
            let next = ccfg.edges.iter().enumerate().find(|(j, e)| {
                e.src == ccfg.edges[at].target
                    && e.take
                    && e.guard.is_none()
                    && left.contains_key(j)
            });
            let Some((j, _)) = next else {
                let untaken: Vec<String> = rest.iter().map(|c| format!("`{}`", name(*c))).collect();
                return Err(format!(
                    "it tests {} and does not take from it next",
                    untaken.join(", ")
                ));
            };
            at = j;
            rest = &left[&j];
        }
        Ok(rings)
    }

    /// A `c.ready` in the guard of a `Sync` send.
    pub(super) fn stale_call(&mut self, edge: &Edge) {
        let (Some(g), Some(Label::Event(Event::Comm(Comm::Send { chan, .. })))) =
            (&edge.guard, &edge.label)
        else {
            return;
        };
        let mut read = BTreeSet::new();
        reads(g, &mut read);
        let ch = self.view.chan(*chan);
        if read.is_empty() || ch.kind != ChannelKind::SyncUni {
            return;
        }
        self.report(
            edge.process,
            g.span.clone(),
            &format!(
                "a ring test guards the call `{}!`: the PD tests the ring and then waits in the \
                 call, and the ring may fill meanwhile, which the model does not show — test in a \
                 step before the call; {VOIDS}",
                ch.name
            ),
        );
    }

    /// A receive or IRQ await off the head.
    pub(super) fn stray_receive(&mut self, edge: &Edge) {
        let Some(on) = Receive::of(edge) else {
            return;
        };
        let name = self.receive_name(on);
        self.report(
            edge.process,
            self.event_span(edge),
            &format!(
                "a receive (`{name}…`) outside the head of the notified body: a message is taken only \
                 where the kernel's invocation starts — receive there, and decide by guards after; {VOIDS}"
            ),
        );
    }

    /// `c?` or `irq?N`, for the reader.
    fn receive_name(&self, on: Receive) -> String {
        match on {
            Receive::Chan(c) => format!("{}?", self.view.chan(c).name),
            Receive::Irq(n) => format!("irq?{n}"),
        }
    }
}
