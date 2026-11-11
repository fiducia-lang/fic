//! Where a `Sync` channel is received. Its send is a protected-procedure
//! call, which the kernel answers by invoking the receiver's `protected`
//! and waits on until it returns, so:
//!
//! - **Receive-headed**: every edge at the head of the `protected` graph is
//!   an unguarded receive on a `Sync` channel, one per channel.
//! - **Run to completion**: no other edge of it receives or awaits an IRQ,
//!   since the caller waits while it runs.
//! - **Only there**: `init` and `notified` never receive a `Sync` channel,
//!   since its call does not notify.
//! - **Not from `init`**: `init` never sends on one, as Lean's `Boot`
//!   (`syncFree`): the model runs `init` committed, so a call from it would
//!   block the callee.
//!
//! Errors, unlike [`super::wellformed`]'s: the C backend has no lowering
//! for any of them.

use crate::ast::ChannelKind;
use crate::base::ChanId;
use crate::ccfg::graph::{Ccfg, Edge, Label};
use crate::ccfg::System;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Comm, Event, ProgramView, Tast};

use super::wellformed::Graph;

/// Every PD's `Sync` receives are its `protected` head, and its `protected`
/// graph runs to completion.
///
/// # Errors
///
/// One diagnostic per finding.
pub fn check_protected(tast: &Tast, system: &System) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, orchestration) in system.programs.iter_enumerated() {
        let mut graph = Graph {
            view: ProgramView::new(tast, pd),
            file: &tast.tenv.pds[pd].fi,
            found: Vec::new(),
        };
        for ccfg in [&orchestration.init, &orchestration.notified] {
            for edge in &ccfg.edges {
                graph.sync_outside_protected(edge);
            }
        }
        for edge in &orchestration.init.edges {
            graph.sync_in_init(edge);
        }
        if let Some(ccfg) = &orchestration.protected {
            graph.protected(ccfg);
        }
        errors.append(&mut graph.found);
    }
    Diagnostics::finish(errors, ())
}

/// The channel `edge` receives on.
fn received(edge: &Edge) -> Option<ChanId> {
    match &edge.label {
        Some(Label::Event(Event::Comm(Comm::Recv { chan, .. }))) => Some(*chan),
        _ => None,
    }
}

impl Graph<'_> {
    /// `edge` is a `Sync` channel's receive.
    fn sync_receive(&self, edge: &Edge) -> Option<ChanId> {
        received(edge).filter(|c| self.view.chan(*c).kind == ChannelKind::SyncUni)
    }

    /// A `Sync` receive in `init` or `notified`.
    fn sync_outside_protected(&mut self, edge: &Edge) {
        if let Some(chan) = self.sync_receive(edge) {
            let name = &self.view.chan(chan).name;
            self.report(
                edge.process,
                self.event_span(edge),
                &format!(
                    "`{name}?` receives a `Sync` channel outside `microkit.protected`: its send is a \
                     protected-procedure call, which only the `protected` process answers"
                ),
            );
        }
    }

    /// A `Sync` send in `init`.
    fn sync_in_init(&mut self, edge: &Edge) {
        let Some(Label::Event(Event::Comm(Comm::Send { chan, .. }))) = &edge.label else {
            return;
        };
        let ch = self.view.chan(*chan);
        if ch.kind == ChannelKind::SyncUni {
            let name = &ch.name;
            self.report(
                edge.process,
                self.event_span(edge),
                &format!(
                    "`{name}!` calls on a `Sync` channel from `microkit.init`: `init` runs before \
                     anything else and calls nothing; call from `notified` or `protected`"
                ),
            );
        }
    }

    /// The `protected` graph: receive-headed on `Sync` channels, once each,
    /// and no receive or IRQ await after.
    fn protected(&mut self, ccfg: &Ccfg) {
        let head: Vec<&Edge> = ccfg.edges.iter().filter(|e| e.src == ccfg.init).collect();
        if head
            .iter()
            .any(|e| e.guard.is_some() || self.sync_receive(e).is_none())
        {
            let process = self
                .view
                .body()
                .entries
                .iter()
                .find(|e| e.platform == "microkit" && e.entry == "protected")
                .map(|e| e.process);
            if let Some(process) = process {
                let decl = &self.view.body().processes[process].sig;
                self.found.push(Diagnostic::at(
                    format!(
                        "process `{}` bound to `microkit.protected` is not receive-headed: each path \
                         at its head must begin with an unguarded receive on a `Sync` channel (`c?`) \
                         — the kernel invokes it for that channel's call",
                        decl.name
                    ),
                    decl.span.clone(),
                    self.file,
                ));
            }
        }
        for (i, edge) in head.iter().enumerate() {
            let Some(chan) = self.sync_receive(edge) else {
                continue;
            };
            if head[..i].iter().any(|e| self.sync_receive(e) == Some(chan)) {
                let name = &self.view.chan(chan).name;
                self.report(
                    edge.process,
                    self.event_span(edge),
                    &format!(
                        "two branches of the protected head receive on `{name}?`: which one answers \
                         the call is not decided — receive once, and decide by guards after"
                    ),
                );
            }
        }
        for edge in ccfg
            .edges
            .iter()
            .filter(|e| e.src != ccfg.init && e.blocks())
        {
            self.report(
                edge.process,
                self.event_span(edge),
                "a receive or IRQ await after the head of `microkit.protected`: the caller waits \
                 while it runs, so it runs to its end without waiting",
            );
        }
    }
}
