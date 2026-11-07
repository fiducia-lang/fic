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
//!
//! The C backend tries a choice's edges in order and hangs when none is
//! enabled, and the flattening theorem takes the partition as a hypothesis,
//! so a violation is a finding, not a type error. The conditions are decided
//! by [`sat`], which can only over-approximate satisfiability: a finding may
//! be spurious, a clean result is a proof.
//!
//! Not checked: `branchWf`, which asks each branch's leaf to be an event
//! prefix or `Div` (no `Skip`, call, `;` or nested `default` choice there).

use std::collections::BTreeMap;
use std::path::Path;

use crate::ast::{BinaryOp, IrqKind, Lit, PrimitiveType, UnaryOp};
use crate::base::{ChanId, EventId, ProcId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::guard::branches_of;
use crate::tast::{Comm, Event, Expr, ExprKind, Proc, ProgramView, Tast, Ty};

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
            ) => Some(span.clone()),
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

/// "when a and b", for a witnessing assignment.
fn when(witness: &[String]) -> String {
    if witness.is_empty() {
        "in some state".to_owned()
    } else {
        format!("when {}", witness.join(" and "))
    }
}

/// The most atoms enumerated (2ⁿ assignments).
const MAX_ATOMS: usize = 16;

/// What the solver found.
pub(super) enum Verdict {
    /// No state satisfies the conjunction.
    Unsat,
    /// Some state may; the atoms of one such assignment, as text.
    Sat(Vec<String>),
    /// Too many atoms to enumerate.
    Unknown,
}

/// A comparison's relation; `!=`, `>` and `>=` are negations or flips.
#[derive(Clone, Copy, Debug)]
enum Rel {
    Eq,
    Lt,
    Le,
}

impl Rel {
    fn symbol(self) -> &'static str {
        match self {
            Rel::Eq => "==",
            Rel::Lt => "<",
            Rel::Le => "<=",
        }
    }
}

enum Atom {
    /// `term rel c`, the term's type holding `range`.
    Cmp {
        term: String,
        rel: Rel,
        c: i128,
        range: (i128, i128),
        text: String,
    },
    Opaque {
        text: String,
    },
}

impl Atom {
    fn text(&self) -> &str {
        match self {
            Atom::Cmp { text, .. } | Atom::Opaque { text } => text,
        }
    }
}

enum Formula {
    Const(bool),
    Atom(usize),
    Not(Box<Formula>),
    And(Vec<Formula>),
    Or(Vec<Formula>),
}

/// How to print an expression: `true` for its key (ids, no names, so
/// equal expressions give equal strings), `false` for the reader.
pub(super) type Render<'a> = &'a dyn Fn(&Expr, bool) -> String;

/// Whether some state makes every `(guard, truth)` hold: `guard` evaluates
/// to `truth`. The satisfiability behind the choice-partition check: is a
/// conjunction of guards, each asserted true or false, satisfiable in some
/// state?
///
/// A guard is a propositional formula over **atoms**. An atom is a
/// comparison `term ⋈ constant` (`⋈` among `==`, `<`, `<=`; the other
/// three are their negations or flips), or an *opaque* bool: a bool
/// variable, a call, a field, any comparison of two non-constants. Equal
/// atoms (compared without spans) are one atom, so a pure call read twice
/// in one state is one value, as the state is the same.
///
/// The atoms are enumerated, and an assignment counts only if it is
/// consistent: the comparison atoms on one term leave a non-empty integer
/// interval inside the term's type (`x == 1` with `x == 2`, `x < 0` of an
/// unsigned `x`, are not). Opaque atoms are free. So "unsatisfiable" is a
/// proof, and "satisfiable" may be spurious: the check can warn on a good
/// choice, and never stays silent on a bad one. More than [`MAX_ATOMS`]
/// atoms is [`Verdict::Unknown`], never an unsat.
pub(super) fn satisfiable(lits: &[(&Expr, bool)], render: Render<'_>) -> Verdict {
    let mut lowering = Lowering {
        atoms: Vec::new(),
        index: BTreeMap::new(),
        render,
    };
    let formulas: Vec<Formula> = lits
        .iter()
        .map(|(guard, truth)| {
            let f = lowering.lower(guard);
            if *truth {
                f
            } else {
                Formula::Not(Box::new(f))
            }
        })
        .collect();
    let atoms = lowering.atoms;
    if atoms.len() > MAX_ATOMS {
        return Verdict::Unknown;
    }
    for bits in 0u32..(1 << atoms.len()) {
        let value = |i: usize| bits >> i & 1 == 1;
        if formulas.iter().all(|f| eval(f, &value)) && consistent(&atoms, &value) {
            let witness = atoms
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    if value(i) {
                        a.text().to_owned()
                    } else {
                        format!("!({})", a.text())
                    }
                })
                .collect();
            return Verdict::Sat(witness);
        }
    }
    Verdict::Unsat
}

fn eval(f: &Formula, value: &dyn Fn(usize) -> bool) -> bool {
    match f {
        Formula::Const(b) => *b,
        Formula::Atom(i) => value(*i),
        Formula::Not(f) => !eval(f, value),
        Formula::And(fs) => fs.iter().all(|f| eval(f, value)),
        Formula::Or(fs) => fs.iter().any(|f| eval(f, value)),
    }
}

/// Whether the comparison atoms, so assigned, leave every term a value.
fn consistent(atoms: &[Atom], value: &dyn Fn(usize) -> bool) -> bool {
    // Per term: the interval and the points it may not take.
    let mut terms: BTreeMap<&str, ((i128, i128), Vec<i128>)> = BTreeMap::new();
    for (i, atom) in atoms.iter().enumerate() {
        let Atom::Cmp {
            term,
            rel,
            c,
            range,
            ..
        } = atom
        else {
            continue;
        };
        let ((lo, hi), holes) = terms.entry(term).or_insert((*range, Vec::new()));
        match (rel, value(i)) {
            (Rel::Eq, true) => (*lo, *hi) = ((*lo).max(*c), (*hi).min(*c)),
            (Rel::Eq, false) => holes.push(*c),
            (Rel::Lt, true) => *hi = (*hi).min(*c - 1),
            (Rel::Lt, false) => *lo = (*lo).max(*c),
            (Rel::Le, false) => *lo = (*lo).max(*c + 1),
            (Rel::Le, true) => *hi = (*hi).min(*c),
        }
    }
    terms.values().all(|((lo, hi), holes)| {
        let mut holes: Vec<i128> = holes
            .iter()
            .copied()
            .filter(|h| lo <= h && h <= hi)
            .collect();
        holes.sort_unstable();
        holes.dedup();
        lo <= hi && !usize::try_from(hi - lo + 1).is_ok_and(|n| n <= holes.len())
    })
}

struct Lowering<'a> {
    atoms: Vec<Atom>,
    index: BTreeMap<String, usize>,
    render: Render<'a>,
}

impl Lowering<'_> {
    fn lower(&mut self, e: &Expr) -> Formula {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => Formula::Const(*b),
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => Formula::Not(Box::new(self.lower(operand))),
            ExprKind::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
            } => Formula::And(vec![self.lower(lhs), self.lower(rhs)]),
            ExprKind::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
            } => Formula::Or(vec![self.lower(lhs), self.lower(rhs)]),
            ExprKind::Binary { op, lhs, rhs } if op.is_comparison() => self.compare(*op, lhs, rhs),
            _ => self.opaque(e),
        }
    }

    /// `lhs op rhs`, normalised to `a rel b` under a possible negation.
    fn compare(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> Formula {
        let (rel, a, b, negate) = match op {
            BinaryOp::Eq => (Rel::Eq, lhs, rhs, false),
            BinaryOp::Ne => (Rel::Eq, lhs, rhs, true),
            BinaryOp::Lt => (Rel::Lt, lhs, rhs, false),
            BinaryOp::Le => (Rel::Le, lhs, rhs, false),
            BinaryOp::Gt => (Rel::Lt, rhs, lhs, false),
            _ => (Rel::Le, rhs, lhs, false),
        };
        let f = match (constant(a), constant(b)) {
            (Some(x), Some(y)) => Formula::Const(match rel {
                Rel::Eq => x == y,
                Rel::Lt => x < y,
                Rel::Le => x <= y,
            }),
            (None, Some(c)) => self.cmp(a, rel, c),
            // `c rel t`: `c == t` is `t == c`; `c < t` is `¬(t <= c)`;
            // `c <= t` is `¬(t < c)`.
            (Some(c), None) => match rel {
                Rel::Eq => self.cmp(b, Rel::Eq, c),
                Rel::Lt => Formula::Not(Box::new(self.cmp(b, Rel::Le, c))),
                Rel::Le => Formula::Not(Box::new(self.cmp(b, Rel::Lt, c))),
            },
            (None, None) => {
                let key = format!(
                    "{} {} {}",
                    (self.render)(a, true),
                    rel.symbol(),
                    (self.render)(b, true)
                );
                let text = format!(
                    "{} {} {}",
                    (self.render)(a, false),
                    rel.symbol(),
                    (self.render)(b, false)
                );
                self.atom(format!("o:{key}"), Atom::Opaque { text })
            }
        };
        if negate {
            Formula::Not(Box::new(f))
        } else {
            f
        }
    }

    /// `term rel c`: a comparison atom, or opaque if `term` is no integer.
    fn cmp(&mut self, term: &Expr, rel: Rel, c: i128) -> Formula {
        let key = (self.render)(term, true);
        let text = format!("{} {} {c}", (self.render)(term, false), rel.symbol());
        match range(&term.ty) {
            Some(range) => self.atom(
                format!("c:{key}|{rel:?}|{c}"),
                Atom::Cmp {
                    term: key,
                    rel,
                    c,
                    range,
                    text,
                },
            ),
            None => self.atom(format!("o:{key}|{rel:?}|{c}"), Atom::Opaque { text }),
        }
    }

    fn opaque(&mut self, e: &Expr) -> Formula {
        let key = format!("o:{}", (self.render)(e, true));
        let text = (self.render)(e, false);
        self.atom(key, Atom::Opaque { text })
    }

    fn atom(&mut self, key: String, atom: Atom) -> Formula {
        let next = self.atoms.len();
        let i = *self.index.entry(key).or_insert(next);
        if i == next {
            self.atoms.push(atom);
        }
        Formula::Atom(i)
    }
}

/// The value of an integer literal, `-` included.
fn constant(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Lit(Lit::Int(v)) => Some(i128::from(*v)),
        ExprKind::Lit(Lit::Hex(v)) => Some(i128::from(*v)),
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => constant(operand).map(|v| -v),
        _ => None,
    }
}

/// The values of an integer type; `None` for a bool, a struct or an array.
fn range(ty: &Ty) -> Option<(i128, i128)> {
    use PrimitiveType as P;
    let unsigned = |bits: u32| Some((0, (1i128 << bits) - 1));
    let signed = |bits: u32| Some((-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1));
    match ty {
        Ty::Prim(P::Int8) => signed(8),
        Ty::Prim(P::Int16) => signed(16),
        Ty::Prim(P::Int32) => signed(32),
        Ty::Prim(P::Int | P::Int64) => signed(64),
        Ty::Prim(P::UInt8 | P::Byte) => unsigned(8),
        Ty::Prim(P::UInt16) => unsigned(16),
        Ty::Prim(P::UInt32) => unsigned(32),
        Ty::Prim(P::UInt | P::UInt64 | P::Address) | Ty::Addr(_) => unsigned(64),
        Ty::Prim(P::Bool) | Ty::Struct(_) | Ty::Array { .. } => None,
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
