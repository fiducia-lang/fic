//! The checks on what a branch starts with, its [`Head`]: the Wf3 choice
//! partition and the bare guard (`WellFormed.lean`'s `choicesWf`), the
//! `default` heads (`defaultRecvFree`), and the receive-headed `notified`
//! process (`Microkit.lean`'s `recvHeaded`).
//!
//! At every choice of the notified body (`wellformed.rs`), under the ⊤-guard convention
//! (`branchesOf`, [`branches_of`]: an unguarded branch is `[⊤]`-guarded and
//! nested guards conjoin):
//!
//! - **Disjoint** (`branchesDisjoint`): two branches with the *same head*
//!   (the same computation event, the same send channel, the same receive
//!   channel, the same IRQ end; a branch with no event heads `none`, equal
//!   to any other) never both fire, in any state, not only a reachable
//!   one. Branches with different heads need no proof.
//! - **Exhaustive** (`branchesExhaustive`), for a choice without `default`:
//!   some branch's condition holds in every state. A choice with a
//!   `default` needs disjointness only.
//! - **No bare guard**: `choicesWf (.guard _ _) = False`. A guard outside a
//!   choice blocks for ever when it is false.
//! - **No receive under a `default`** (`defaultRecvFree`): the default
//!   fires when no branch guard holds, and a guard cannot see that a buffer
//!   is empty.
//!
//! The first three ride on the body walk of `wellformed.rs` ([`Walk`]); the
//! receive-headed check looks at the head of that body only.
//!
//! Not checked: `branchWf`, which asks each branch's leaf to be an event
//! prefix or `Div` (no `Skip`, call, `;` or nested `default` choice there).

use std::ops::Range;

use crate::ast::{IrqKind, Lit};
use crate::base::{ChanId, EventId, ProcId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::guard::branches_of;
use crate::tast::{Body, Comm, Event, Expr, ExprKind, Proc, Tast};

use super::wellformed::{satisfiable, Verdict, Walk};

/// What a branch starts with, for "the same event".
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Head {
    Comp(EventId),
    Send(ChanId),
    Recv(ChanId),
    Irq(u32, IrqKind),
    Hang,
}

impl Head {
    /// The head of a branch's leaf; `None` when no event starts it.
    pub(super) fn of(leaf: &Proc) -> Option<Head> {
        match leaf {
            Proc::Prefix(Event::Comp { event, .. }, _) => Some(Head::Comp(*event)),
            Proc::Prefix(Event::Comm(Comm::Send { chan, .. }), _) => Some(Head::Send(*chan)),
            Proc::Prefix(Event::Comm(Comm::Recv { chan, .. }), _) => Some(Head::Recv(*chan)),
            Proc::Prefix(Event::Irq { irq, kind }, _) => Some(Head::Irq(*irq, *kind)),
            Proc::Div => Some(Head::Hang),
            _ => None,
        }
    }

    /// A receive or an IRQ await: a head whose enabledness the local state
    /// cannot decide.
    fn is_receive(self) -> bool {
        matches!(self, Head::Recv(_) | Head::Irq(_, IrqKind::Await))
    }

    /// The span of the event at a leaf's head, when the event has one (an
    /// IRQ end has none).
    pub(super) fn event_span(leaf: &Proc) -> Option<Range<usize>> {
        match leaf {
            Proc::Prefix(
                Event::Comp { span, .. }
                | Event::Comm(Comm::Send { span, .. } | Comm::Recv { span, .. }),
                _,
            ) => Some(span.clone()),
            _ => None,
        }
    }
}

impl Walk<'_> {
    /// Wf3 at one choice: same-head branches are disjoint, a plain choice
    /// is exhaustive.
    pub(super) fn partition(&mut self, branches: &[Proc], has_default: bool) {
        let tree = branches_of(branches);
        let render = |e: &Expr, ids: bool| self.render(e, ids);
        let mut found = Vec::new();
        for (i, (a, leaf_a)) in tree.iter().enumerate() {
            for (b, leaf_b) in &tree[i + 1..] {
                let head = Head::of(leaf_a);
                if head != Head::of(leaf_b) {
                    continue;
                }
                let name = self.head_name(head);
                let (what, hint) = match satisfiable(&[(a, true), (b, true)], &render) {
                    Verdict::Unsat => continue,
                    Verdict::Sat(w) => (format!("can both be enabled {}", when(&w)), ""),
                    Verdict::Unknown => (
                        "could not be shown exclusive: too many conditions".to_owned(),
                        "",
                    ),
                };
                found.push((
                    self.span(b, leaf_b),
                    format!("two branches starting with {name} {what}{hint}"),
                ));
            }
        }
        if !has_default {
            let conds: Vec<(&Expr, bool)> = tree.iter().map(|(cond, _)| (cond, false)).collect();
            let what = match satisfiable(&conds, &render) {
                Verdict::Unsat => None,
                Verdict::Sat(w) => Some(format!("no branch is enabled {}", when(&w))),
                Verdict::Unknown => {
                    Some("could not be shown exhaustive: too many conditions".to_owned())
                }
            };
            if let (Some(what), Some((cond, leaf))) = (what, tree.first()) {
                found.push((
                    self.span(cond, leaf),
                    format!("a choice with no `default`: {what}, and the process blocks for ever — add a `default`"),
                ));
            }
        }
        for (span, message) in found {
            self.report(span, &message);
        }
    }

    /// A guard outside a choice.
    pub(super) fn bare_guard(&mut self, guard: &Expr) {
        self.report(
            guard.span.clone(),
            &format!(
                "guard `[{}]` outside a choice: when it is false no step is enabled and the process blocks for ever — put it in a choice with a `default`",
                self.render(guard, false)
            ),
        );
    }

    /// `defaultRecvFree` at a choice with a `default`: no branch heads a
    /// receive.
    pub(super) fn default_heads(&mut self, branches: &[Proc]) {
        for (_, leaf) in branches_of(branches) {
            let what = match Head::of(leaf) {
                Some(Head::Recv(chan)) => self.view.chan(chan).name.clone(),
                Some(Head::Irq(irq, IrqKind::Await)) => format!("irq {irq}"),
                _ => continue,
            };
            let span = Head::event_span(leaf).unwrap_or_else(|| self.process_span());
            self.report(
                span,
                &format!(
                    "a branch of a `default` choice may not begin with a receive (`{what}?…`) — the default's guard cannot see an empty buffer"
                ),
            );
        }
    }

    fn head_name(&self, head: Option<Head>) -> String {
        match head {
            Some(Head::Comp(e)) => format!("`{}`", self.view.body().events[e].sig.name),
            Some(Head::Send(c)) => format!("`{}!`", self.view.chan(c).name),
            Some(Head::Recv(c)) => format!("`{}?`", self.view.chan(c).name),
            Some(Head::Irq(n, IrqKind::Await)) => format!("`irq?{n}`"),
            Some(Head::Irq(n, IrqKind::Ack)) => format!("`irq!{n}`"),
            Some(Head::Hang) => "`Div`".to_owned(),
            None => "no event".to_owned(),
        }
    }

    /// `e` printed: by ids when `ids` (a key: equal expressions, equal
    /// strings, whatever their spans), by names for the reader.
    fn render(&self, e: &Expr, ids: bool) -> String {
        let go = |e: &Expr| self.render(e, ids);
        match &e.kind {
            ExprKind::Lit(Lit::Int(v)) => v.to_string(),
            ExprKind::Lit(Lit::Hex(v)) => format!("{v:#x}"),
            ExprKind::Lit(Lit::Bool(v)) => v.to_string(),
            ExprKind::Var(v) if ids => format!("{v:?}"),
            ExprKind::Var(v) => self.view.var(self.process, *v).to_owned(),
            ExprKind::Vaddr(m) => format!("{}.vaddr", self.view.tenv.mappings[*m].name),
            ExprKind::Paddr(m) => format!("{}.paddr", self.view.tenv.mappings[*m].name),
            ExprKind::Call(call) => {
                let args: Vec<String> = call.args.iter().map(go).collect();
                let callee = if ids {
                    format!("{:?}", call.callee)
                } else {
                    self.view.tenv.ffis[call.callee].name.clone()
                };
                format!("{callee}({})", args.join(", "))
            }
            ExprKind::Cast { expr, ty } => format!("({} as {ty:?})", go(expr)),
            ExprKind::Sizeof { ty, .. } => format!("sizeof({ty:?})"),
            ExprKind::Unary { op, operand } => format!("{}{}", op.symbol(), go(operand)),
            ExprKind::Binary { op, lhs, rhs } => {
                format!("({} {} {})", go(lhs), op.symbol(), go(rhs))
            }
            ExprKind::Field { base, field, .. } if ids => format!("{}.#{field}", go(base)),
            ExprKind::Field { base, field, .. } => {
                format!("{}.{}", go(base), self.view.field(&base.ty, *field).name)
            }
        }
    }
}

/// The process bound to `microkit.notified` is receive-headed
/// (`Microkit.lean`'s `recvHeaded`): its head — through `[]`, the left of
/// `;` and a helper's body — is a receive (`c?x`) or an IRQ await
/// (`irq?N`); no guard and no `default` at the top. The kernel invokes the
/// handler for a message, which the head consumes; a handler whose head can
/// run without one never returns to the kernel.
///
/// # Errors
///
/// One diagnostic per such entry point, at its declaration.
pub fn check_recv_headed(tast: &Tast) -> Result<(), Diagnostics> {
    let Tast { tenv, bodies } = tast;
    let mut errors = Vec::new();
    for (pd, body) in bodies.iter_enumerated() {
        let bound = |entry: &str| {
            body.entries
                .iter()
                .find(|e| e.platform == "microkit" && e.entry == entry)
                .map(|e| e.process)
        };
        // An unbound entry point is the backend's diagnostic, not this one's.
        let (Some(_), Some(notified)) = (bound("init"), bound("notified")) else {
            continue;
        };
        let decl = &body.processes[notified].sig;
        let mut visiting = vec![notified];
        if !recv_headed(&body.processes[notified].body, body, &mut visiting) {
            errors.push(Diagnostic::at(
                format!(
                    "process `{}` bound to `microkit.notified` is not receive-headed: each path at its head must begin with a receive (`c?x`) or an IRQ await (`irq?N`) — the kernel invokes it for a message",
                    decl.name
                ),
                decl.span.clone(),
                &tenv.pds[pd].fi,
            ));
        }
    }
    Diagnostics::finish(errors, ())
}

/// `visiting`: the processes whose bodies are being unfolded, so a
/// reference back to one of them is not unfolded again.
fn recv_headed(term: &Proc, body: &Body, visiting: &mut Vec<ProcId>) -> bool {
    match term {
        Proc::Prefix(..) => Head::of(term).is_some_and(Head::is_receive),
        Proc::Choice {
            branches,
            default: None,
        } => branches.iter().all(|b| recv_headed(b, body, visiting)),
        // Declarations are not steps: the head is the first step after them.
        Proc::Seq(parts) => parts
            .iter()
            .find(|p| !matches!(p, Proc::Decl(_)))
            .is_some_and(|first| recv_headed(first, body, visiting)),
        Proc::Ref { process, .. } => {
            if visiting.contains(process) {
                return false;
            }
            visiting.push(*process);
            let headed = recv_headed(&body.processes[*process].body, body, visiting);
            visiting.pop();
            headed
        }
        Proc::Skip | Proc::Div | Proc::Decl(_) | Proc::Guard(..) | Proc::Choice { .. } => false,
    }
}

/// "when a and b", for a witnessing assignment.
fn when(witness: &[String]) -> String {
    if witness.is_empty() {
        "in some state".to_owned()
    } else {
        format!("when {}", witness.join(" and "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tast::env::built;
    use crate::wfcheck::check_bodies;

    /// The variables and events the fixtures use.
    const DECLS: &str = "g: bool; h: bool; b: bool; x: int32; u: uint8;\n\
        evt a: {}\nevt b: {}\nevt e: {}\nevt poll: {}\nevt fwd: {}\n";

    /// The body walk over one program `p`.
    fn rast(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let (tast, _) = built(fis, &[("p", &format!("{fi}\n{DECLS}"))]).expect("builds");
        check_bodies(&tast)
    }

    const PD: &str =
        "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan c = q --> p;\nChan d = q --> p;";

    #[test]
    fn receive_under_default_is_rejected() {
        let err = rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { [b] c? -> Skip default a -> Skip; }",
        )
        .unwrap_err();
        assert!(
            err.0[0]
                .message()
                .contains("may not begin with a receive (`c?…`)"),
            "{}",
            err.0[0].message()
        );
        // A plain choice may head with receives.
        assert!(rast(
            PD,
            "@bind(microkit.init) proc Init() { Skip; }\n\
             @bind(microkit.notified) proc Notified() { c? -> Skip [] d? -> Skip; }",
        )
        .is_ok());
    }

    /// The receive-headed check over one program `p`.
    fn heads(fi: &str) -> Result<(), Diagnostics> {
        // `q` only sends, so no handler of its own could be receive-headed:
        // it binds nothing, and the check has only `p` to look at.
        let (tast, _) = built(PD, &[("p", &format!("{fi}\n{DECLS}")), ("q", "")]).expect("builds");
        check_recv_headed(&tast)
    }

    #[test]
    fn notified_must_be_receive_headed() {
        const INIT: &str = "@bind(microkit.init) proc Init() { Skip; }\n";
        for body in [
            "Skip;",
            "a -> c? -> Notified();",
            "[g] c? -> Notified();",
            "c? -> Notified() default Skip;",
            "Step(); c? -> Notified();",
        ] {
            let err = heads(&format!(
                "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\nproc Step() {{ a -> Skip; }}"
            ))
            .unwrap_err();
            assert!(
                err.0[0]
                    .message()
                    .contains("`Notified` bound to `microkit.notified` is not receive-headed"),
                "{body}: {}",
                err.0[0].message()
            );
            assert_eq!(err.0[0].filename(), Some("p.fi"));
        }
        for body in [
            "c? -> Notified();",
            "y: int; c? -> Notified();",
            "c? -> a -> Skip [] d? -> Skip; Notified();",
            "Loop();",
            "irq?7 -> Notified();",
        ] {
            assert!(
                heads(&format!(
                    "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\nproc Loop() {{ c? -> Loop(); }}"
                ))
                .is_ok(),
                "{body}"
            );
        }
    }

    /// The findings on process `T { body }`, as messages.
    fn findings_with(decls: &str, body: &str) -> Vec<String> {
        let fi = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}\n\
             @bind(microkit.notified) proc Notified() {{ c? -> T(); }}\n\
             proc T() {{ {body} }}\n{decls}"
        );
        let (tast, _) = built(PD, &[("p", &fi)]).expect("builds");
        match check_bodies(&tast) {
            Ok(()) => Vec::new(),
            Err(found) => found.0.iter().map(|d| d.message().to_owned()).collect(),
        }
    }

    fn findings(body: &str) -> Vec<String> {
        findings_with(DECLS, body)
    }

    #[test]
    fn init_and_an_unreferenced_process_are_not_walked() {
        let fi =
            "@bind(microkit.init) proc Init() { [g] a -> Skip [] [h] a -> Skip default Skip; }\n\
                  @bind(microkit.notified) proc Notified() { c? -> Skip; }\n\
                  proc Alone() { [g] a -> Skip [] [h] a -> Skip default Skip; }\n";
        let (tast, _) = built(PD, &[("p", &format!("{fi}{DECLS}"))]).expect("builds");
        assert!(check_bodies(&tast).is_ok());
        // Referenced, the same choice is found.
        let (tast, _) = built(
            PD,
            &[(
                "p",
                &format!("{}{DECLS}", fi.replace("c? -> Skip", "c? -> Alone()")),
            )],
        )
        .expect("builds");
        assert_eq!(check_bodies(&tast).unwrap_err().0.len(), 1);
    }

    #[test]
    fn a_partition_is_clean() {
        for body in [
            // The diode's shape: different heads, so no proof is owed.
            "[g && !h] a -> Skip [] [g && h] e -> Skip default Skip;",
            "[g] a -> Skip [] [!g] e -> Skip;",
            "[g] a -> Skip [] [!g] a -> Skip;",
            "[x >= 0] a -> Skip [] [x < 0] e -> Skip;",
            "[x > 3] a -> Skip [] [x <= 3] a -> Skip;",
            "[3 < x] a -> Skip [] [x <= 3] e -> Skip;",
            "[x == 1] a -> Skip [] [x == 2] a -> Skip default Skip;",
            "[x == 1] a -> Skip [] [x != 1] a -> Skip;",
            // An unguarded branch is exhaustive; different heads are disjoint.
            "c? -> Skip [] d? -> Skip;",
            "[g] a -> Skip [] e -> Skip;",
            // `u < 0` never holds of an unsigned value.
            "[u < 0] a -> Skip [] [g] a -> Skip default Skip;",
            // A guard under a default is not bare.
            "[g] a -> Skip default Skip;",
        ] {
            assert_eq!(findings(body), Vec::<String>::new(), "{body}");
        }
    }

    #[test]
    fn same_head_branches_that_can_both_fire_are_found() {
        for (body, atoms) in [
            ("[g] a -> Skip [] [h] a -> Skip default Skip;", "g and h"),
            ("[g] a -> Skip [] a -> Skip default Skip;", "g"),
            ("[x < 5] a -> Skip [] [x > 3] a -> Skip default Skip;", "x"),
            ("c? -> Skip [] c? -> Skip;", "in some state"),
        ] {
            let found = findings(body);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(
                found[0].contains("can both be enabled"),
                "{body}: {found:?}"
            );
            assert!(found[0].contains(atoms), "{body}: {found:?}");
            assert!(found[0].starts_with("process `T`"), "{found:?}");
        }
    }

    #[test]
    fn a_plain_choice_that_can_fall_through_is_found() {
        for (body, atoms) in [
            ("[g] a -> Skip [] [h] e -> Skip;", "!(g) and !(h)"),
            ("[x == 1] a -> Skip [] [x == 2] e -> Skip;", "x"),
        ] {
            let found = findings(body);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(
                found[0].contains("no branch is enabled") && found[0].contains(atoms),
                "{body}: {found:?}"
            );
        }
    }

    #[test]
    fn a_bare_guard_is_found() {
        for body in ["[g] a -> Skip;", "a -> Skip; [x == 1] e -> Skip;"] {
            let found = findings(body);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(found[0].contains("outside a choice"), "{body}: {found:?}");
        }
    }

    #[test]
    fn too_many_conditions_is_not_a_proof() {
        let vars: Vec<String> = (0..17).map(|i| format!("v{i}")).collect();
        let decls = format!("{}: bool;\nevt a: {{}}\n", vars.join(": bool; "));
        let guard = vars.join(" && ");
        let body = format!("[{guard}] a -> Skip [] [{guard}] a -> Skip default Skip;");
        let found = findings_with(&decls, &body);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("too many conditions"), "{found:?}");
    }
}
