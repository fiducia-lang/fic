//! Well-formedness of choices: **Wf3**, the choice partition
//! (`WellFormed.lean`'s `choicesWf`), as [`check_choices`].
//!
//! At every choice of a process body, under the ⊤-guard convention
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
//! - **Event-headed** (`branchWf`): every branch, under its guards and
//!   nested plain choices, ends in an event prefix or `Div`; not `Skip`, a
//!   call, a sequence or a `default` choice. A choice is decided by the
//!   event a branch starts with. A branch with none is taken by a silent
//!   step, which the C backend resolves by edge order and the UPPAAL model
//!   by nondeterminism, and which the disjointness above never compares
//!   with an event branch: `e -> P [] Skip` is a race, not a choice. The
//!   `default` arm is free: it fires when no branch's event does.
//!
//! The C backend tries a choice's edges in order and hangs when none is
//! enabled, and the flattening theorem takes the partition as a hypothesis,
//! so a violation is a finding, not a type error. The conditions are decided
//! by [`sat`], which can only over-approximate satisfiability: a finding may
//! be spurious, a clean result is a proof.

use std::path::Path;

use crate::ast::IrqKind;
use crate::base::{ChanId, EventId, ProcId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::guard::branches_of;
use crate::tast::{Comm, Event, Expr, ExprKind, Proc, ProgramView, Tast};

use super::sat::{satisfiable, Verdict};

/// What a branch starts with, for "the same event".
#[derive(Clone, Copy, PartialEq)]
enum Head {
    Comp(EventId),
    Send(ChanId),
    Recv(ChanId),
    Irq(u32, IrqKind),
    Hang,
}

/// Check every choice of every process body.
///
/// # Errors
///
/// One diagnostic per pair of same-head branches that can both fire, per
/// plain choice with a state where no branch fires, and per bare guard; one
/// per choice too large to decide.
pub fn check_choices(tast: &Tast) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for (pd, _) in tast.bodies.iter_enumerated() {
        let view = ProgramView::new(tast, pd);
        let file = &tast.tenv.pds[pd].fi;
        for (process, body) in view.body().processes.iter_enumerated() {
            let mut walk = Walk {
                view,
                process,
                file,
                errors: Vec::new(),
            };
            walk.term(&body.body);
            errors.append(&mut walk.errors);
        }
    }
    Diagnostics::finish(errors, ())
}

/// The walk over one process body.
struct Walk<'a> {
    view: ProgramView<'a>,
    process: ProcId,
    file: &'a Path,
    errors: Vec<Diagnostic>,
}

impl Walk<'_> {
    fn term(&mut self, term: &Proc) {
        match term {
            Proc::Skip | Proc::Div | Proc::Decl(_) | Proc::Ref { .. } => {}
            Proc::Prefix(_, rest) => self.term(rest),
            Proc::Seq(parts) => {
                for part in parts {
                    self.term(part);
                }
            }
            Proc::Guard(guard, inner) => {
                self.report(
                    guard.span.clone(),
                    &format!(
                        "guard `[{}]` outside a choice: when it is false no step is enabled and the process blocks for ever — put it in a choice with a `default`",
                        self.render(guard, false)
                    ),
                );
                self.term(inner);
            }
            Proc::Choice { branches, default } => {
                self.choice(branches, default.is_some());
                for branch in branches {
                    self.branch(branch);
                }
                if let Some(arm) = default {
                    self.term(arm);
                }
            }
        }
    }

    /// Inside a branch tree: guards and plain choices are the tree, checked
    /// once at its top, and a leaf is an ordinary term.
    fn branch(&mut self, term: &Proc) {
        match term {
            Proc::Guard(_, inner) => self.branch(inner),
            Proc::Choice {
                branches,
                default: None,
            } => {
                for branch in branches {
                    self.branch(branch);
                }
            }
            leaf => self.term(leaf),
        }
    }

    fn choice(&mut self, branches: &[Proc], has_default: bool) {
        let tree = branches_of(branches);
        let render = |e: &Expr, ids: bool| self.render(e, ids);
        let mut found = Vec::new();
        for (cond, leaf) in &tree {
            if Self::head(leaf).is_none() {
                found.push((
                    self.span(cond, leaf),
                    format!(
                        "a branch that is {} starts with no event, so no event decides the \
                         choice in its favour — give it one (`evt pass: {{}}`, then `pass -> …`) \
                         or make it the `default`",
                        self.leaf_kind(leaf)
                    ),
                ));
            }
        }
        for (i, (a, leaf_a)) in tree.iter().enumerate() {
            for (b, leaf_b) in &tree[i + 1..] {
                let head = Self::head(leaf_a);
                if head != Self::head(leaf_b) {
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

    fn report(&mut self, span: std::ops::Range<usize>, message: &str) {
        let name = &self.view.body().processes[self.process].sig.name;
        self.errors.push(Diagnostic::at(
            format!("process `{name}`: {message}"),
            span,
            self.file,
        ));
    }

    /// Where to point for a branch: its guard, else its event, else its process.
    fn span(&self, cond: &Expr, leaf: &Proc) -> std::ops::Range<usize> {
        let event = match leaf {
            Proc::Prefix(
                Event::Comp { span, .. }
                | Event::Comm(Comm::Send { span, .. } | Comm::Recv { span, .. }),
                _,
            )
            | Proc::Ref { span, .. } => Some(span.clone()),
            _ => None,
        };
        if cond.span.end != 0 {
            cond.span.clone()
        } else {
            event.unwrap_or_else(|| self.view.body().processes[self.process].sig.span.clone())
        }
    }

    fn head(leaf: &Proc) -> Option<Head> {
        match leaf {
            Proc::Prefix(Event::Comp { event, .. }, _) => Some(Head::Comp(*event)),
            Proc::Prefix(Event::Comm(Comm::Send { chan, .. }), _) => Some(Head::Send(*chan)),
            Proc::Prefix(Event::Comm(Comm::Recv { chan, .. }), _) => Some(Head::Recv(*chan)),
            Proc::Prefix(Event::Irq { irq, kind }, _) => Some(Head::Irq(*irq, *kind)),
            Proc::Div => Some(Head::Hang),
            _ => None,
        }
    }

    /// A headless leaf, for the reader.
    fn leaf_kind(&self, leaf: &Proc) -> String {
        match leaf {
            Proc::Skip => "`Skip`".to_owned(),
            Proc::Ref { process, .. } => {
                format!(
                    "a call to `{}`",
                    self.view.body().processes[*process].sig.name
                )
            }
            Proc::Seq(_) => "a sequence".to_owned(),
            Proc::Choice { .. } => "a `default` choice".to_owned(),
            Proc::Decl(_) => "a declaration".to_owned(),
            Proc::Div | Proc::Prefix(..) | Proc::Guard(..) => unreachable!("has a head"),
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
            ExprKind::Lit(crate::ast::Lit::Int(v)) => v.to_string(),
            ExprKind::Lit(crate::ast::Lit::Hex(v)) => format!("{v:#x}"),
            ExprKind::Lit(crate::ast::Lit::Bool(v)) => v.to_string(),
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

    const FIS: &str =
        "ProtectionDomain p(100);\nProtectionDomain q(101);\nChan c = q --> p;\nChan d = q --> p;";

    /// The variables and events the choice fixtures use.
    const DECLS: &str = "g: bool; h: bool; x: int32; u: uint8;\nevt a: {}\nevt e: {}\n";

    /// The findings on process `T { body }`, as messages.
    fn findings_with(decls: &str, body: &str) -> Vec<String> {
        let fi = format!(
            "@bind(microkit.init) proc Init() {{ Skip; }}\n\
             @bind(microkit.notified) proc Notified() {{ c? -> Skip; }}\n\
             proc T() {{ {body} }}\n{decls}"
        );
        let (tast, _) = built(FIS, &[("p", &fi)]).expect("builds");
        match check_choices(&tast) {
            Ok(()) => Vec::new(),
            Err(found) => found.0.iter().map(|d| d.message().to_owned()).collect(),
        }
    }

    fn findings(body: &str) -> Vec<String> {
        findings_with(DECLS, body)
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
    fn a_branch_with_no_event_is_found() {
        for (body, kind) in [
            ("[g] a -> Skip [] [!g] Skip;", "`Skip`"),
            ("[g] a -> Skip [] [!g] T();", "a call to `T`"),
            (
                "[g] a -> Skip [] [!g] (a -> Skip; e -> Skip);",
                "a sequence",
            ),
            (
                "[g] a -> Skip [] [!g] ([h] a -> Skip default Skip);",
                "a `default` choice",
            ),
            // Unguarded (the parser admits an unguarded call, not an
            // unguarded `Skip`), beside an event: the same race.
            ("a -> Skip [] T() default Skip;", "a call to `T`"),
        ] {
            let found = findings(body);
            assert_eq!(found.len(), 1, "{body}: {found:?}");
            assert!(
                found[0].contains(&format!("a branch that is {kind} starts with no event")),
                "{body}: {found:?}"
            );
        }
    }

    #[test]
    fn a_default_may_be_headless() {
        for body in [
            "[g] a -> Skip default Skip;",
            "[g] a -> Skip default T();",
            "[g] a -> Skip [] [!g] e -> Skip default (a -> Skip; e -> Skip);",
        ] {
            assert_eq!(findings(body), Vec::<String>::new(), "{body}");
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
