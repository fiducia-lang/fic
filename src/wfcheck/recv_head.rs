//! Where the notified graph takes a message. The kernel invokes `notified`
//! for one message, so:
//!
//! - **Receive-headed** (`recvHeaded`): every edge out of `init` is an
//!   unguarded receive (`c?x`) or IRQ await (`irq?N`).
//! - **One per channel**: no two head edges receive on one channel or await
//!   one IRQ, since which one takes the message is undecided.
//! - **Only at the head**: no other edge receives or awaits an IRQ.
//!
//! A buffered channel is no exception. A PD then waits only at its head,
//! where every branch is a receive that nothing but a message enables. The
//! deadlock freedom the language guarantees is proved of such programs: a
//! receive that a guard can close, or one inside the invocation, lets a PD
//! sleep with a message queued and nothing to wake it. So each finding here
//! says the guarantee is lost ([`VOIDS`]).

use crate::ast::IrqKind;
use crate::base::{ChanId, ProcId};
use crate::ccfg::graph::{Edge, Label};
use crate::error::Diagnostic;
use crate::tast::{Comm, Event};

use super::wellformed::Graph;

/// What breaking a rule of this module costs, closing each finding.
const VOIDS: &str =
    "a program that breaks this rule is outside the deadlock freedom fic guarantees";

/// What a receive takes from: a channel, or an IRQ.
#[derive(Clone, Copy, PartialEq)]
enum Receive {
    Chan(ChanId),
    Irq(u32),
}

impl Receive {
    /// What `edge` receives from, when it receives or awaits an IRQ.
    fn of(edge: &Edge) -> Option<Receive> {
        match &edge.label {
            Some(Label::Event(Event::Comm(Comm::Recv { chan, .. }))) => Some(Receive::Chan(*chan)),
            Some(Label::Event(Event::Irq {
                irq,
                kind: IrqKind::Await,
            })) => Some(Receive::Irq(*irq)),
            _ => None,
        }
    }
}

impl Graph<'_> {
    /// The head, the out-edges of `init` in the graph of `notified`:
    /// receive-headed, one receive per channel or IRQ.
    pub(super) fn head(&mut self, notified: ProcId, head: &[&Edge]) {
        if head.iter().any(|e| !e.blocks() || e.guard.is_some()) {
            let decl = &self.view.body().processes[notified].sig;
            self.found.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with an unguarded receive (`c?x`) or IRQ await (`irq?N`) — the kernel invokes it for a message; {VOIDS}",
                    decl.name
                ),
                decl.span.clone(),
                self.file,
            ));
        }
        for (i, edge) in head.iter().enumerate() {
            let Some(on) = Receive::of(edge) else {
                continue;
            };
            if head[..i].iter().any(|e| Receive::of(e) == Some(on)) {
                let name = self.receive_name(on);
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
