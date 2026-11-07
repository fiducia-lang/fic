//! Where the notified graph takes a message. The kernel invokes
//! `microkit.notified` for a message, and the head consumes it, so:
//!
//! - **Receive-headed** (`Microkit.lean`'s `recvHeaded`): every edge out of
//!   `init` is an unguarded receive (`c?x`) or IRQ await (`irq?N`). A head
//!   that can run without a message never returns to the kernel.
//! - **One receive per channel at the head**: two head edges receiving on
//!   one channel, or awaiting one IRQ, leave undecided which one takes the
//!   message.
//! - **Receives only at the head**: a receive off `init` waits for a
//!   message inside the invocation, which the kernel does not deliver there.
//!
//! The head is read off the graph, where flatten has already unfolded `[]`,
//! the left of `;` and a helper's body into the out-edges of `init`.

use crate::ast::IrqKind;
use crate::base::{ChanId, ProcId};
use crate::ccfg::graph::{Ccfg, Edge, Label};
use crate::error::Diagnostic;
use crate::tast::{Comm, Event};

use super::wellformed::Graph;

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
    /// The head of the graph of `notified`: receive-headed, one receive per
    /// channel or IRQ.
    pub(super) fn head(&mut self, notified: ProcId, ccfg: &Ccfg) {
        let head: Vec<&Edge> = ccfg.out_edges(ccfg.init).collect();
        if head.iter().any(|e| e.guard.is_some() || !e.blocks()) {
            let decl = &self.view.body().processes[notified].sig;
            self.found.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with a receive (`c?x`) or an IRQ await (`irq?N`) — the kernel invokes it for a message",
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
                         message is not decided — receive once, and decide by guards after"
                    ),
                );
            }
        }
    }

    /// A receive off the head.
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
                 where the kernel's invocation starts — receive there, and decide by guards after"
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
