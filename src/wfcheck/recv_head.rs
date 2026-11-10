//! Where the notified graph takes a message. The kernel invokes `notified`
//! for one message, so:
//!
//! - **Receive-headed** (`recvHeaded`): every edge out of `init` is an
//!   unguarded receive (`c?x`) or IRQ await (`irq?N`). A receive on a
//!   buffered channel may be guarded: its ring is tested on every pass, guard
//!   first, so while the guard is false its values stay queued.
//! - **One per channel**: no two head edges receive on one channel or await
//!   one IRQ, since which one takes the message is undecided.
//! - **Only at the head**: no other edge receives a signal or awaits an
//!   IRQ, since no notification arrives inside the invocation. A buffered
//!   receive may: it tests its ring, which the generated `notified` does on
//!   every pass, whichever channel notified.

use crate::ast::IrqKind;
use crate::base::{ChanId, ProcId};
use crate::ccfg::graph::{Edge, Label};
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
    /// The head, the out-edges of `init` in the graph of `notified`:
    /// receive-headed, one receive per channel or IRQ.
    pub(super) fn head(&mut self, notified: ProcId, head: &[&Edge]) {
        let unguarded = |e: &&Edge| e.guard.is_none() || self.buffered(e);
        if head.iter().any(|e| !e.blocks() || !unguarded(e)) {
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

    /// `edge` receives on a buffered channel.
    fn buffered(&self, edge: &Edge) -> bool {
        matches!(Receive::of(edge), Some(Receive::Chan(c)) if self.view.chan(c).buffer.is_some())
    }

    /// A signal receive or IRQ await off the head.
    pub(super) fn stray_receive(&mut self, edge: &Edge) {
        let Some(on) = Receive::of(edge) else {
            return;
        };
        if self.buffered(edge) {
            return;
        }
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
