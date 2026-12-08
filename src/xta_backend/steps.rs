//! A ring a Pancake file works (`by "ring.pnk"`) in the model: the ring's
//! words, and one transition for each load and store an end makes.
//!
//! The steps are `ccfg/steps.rs`'s, the table `foreign/pnk/model.rs` renders
//! as the Viper model a ring file is proved against. Here the same rows are
//! transitions, so `verifyta` interleaves the two ends of a ring at every
//! load and store. filib's own ring stays a `queue`, which sends and
//! receives in one step each.
//!
//! ## The ring
//!
//! `ring q_c` holds the words: `tail`, `head` and `signalled` (the flag,
//! false while the receiver asks), the slots beside it in `q_c_val`, and
//! Microkit's pending notification `pend_c` as for any ring. Two more fields
//! are for queries and decide nothing: `length`, the count, and `sending`,
//! true from a sender's put until its send returns. A value is in the ring
//! for a few steps before its sender has looked at the flag, so "a value
//! and nobody notified" is no lost wake-up while `sending` holds.
//!
//! An end's view of its ring is the table's: its own index, read off the
//! ring since only this end stores it; the other end's as last loaded,
//! `peer_c`; for the sender the flag as loaded, `flag_c`. They are a call's
//! locals, cleared when it returns, but for the view a look hands the take
//! of the same receive.
//!
//! ## A call
//!
//! [`Site::call`] walks one [`Op`] from a location: a location for each step
//! made, `<location>_<channel>_<step>`, entered by the transition that makes
//! it. Where the table gives a step several continuations, what each needs
//! is its guard, on the view. Where it gives one, what that needs is an
//! obligation, an `assert` (`ring_needs`). A call that ends after a step
//! whatever was seen ends in that step's transition; the notify a send owes
//! is a step of its own, after the claim.
//!
//! ## Around a call
//!
//! The model follows the generated C (`c_backend/machine.rs`, `ring.rs`):
//!
//! | In the program | In the C | Here |
//! |---|---|---|
//! | `c!v` | `send`, then notify on 2 | [`Site::send`] |
//! | `c?x` waited on | `ask`, then `take` | [`Site::wait`] |
//! | a join `[a.ready && b.ready] a?x` | `ask(a) && ask(b) &&` the receive | an ask for each, in that order, then the receive |
//! | a failed ask where the PD waits | the next arm, or back to the kernel | the next arm's first step, or the end of an invocation |
//! | a take | `ask`, `take`, hang if empty | [`Site::take`]: an empty ring ends in `<location>_<channel>_empty`, which nothing leaves |
//! | `c.ready` in a step's guard | one look on arriving | [`Site::looks`], the guard on what it saw (`seen_c`) |
//! | woken | one kernel receive collects every pending channel, then `notified` runs once for each | one wake clears them and counts them ([`OWED`]); the arms are tested that many times before the PD sleeps |
//!
//! A guard on a wait that is not a join is outside what the head check
//! accepts (`wfcheck/recv_head.rs`). As in `queue`, it is taken to ask on
//! every ring it reads and then to be decided on the answers; the C stops
//! at the first operand that decides it.
//!
//! ## What is asserted, and what needs a query
//!
//! A load of the other end's index asserts the ring holds no more than its
//! slots (`ring_seen`), which is what the Viper model assumes there. An
//! obligation is an `assert`. `length` is bounded, so a put on a full ring
//! or a take from an empty one is out of range. Each stops `verifyta` with
//! an error, but only on a query that explores every state (`A[]`): a
//! witness query (`E<>`) may be satisfied before the failing step is tried.
//! They hold of every model this module writes if the table is right: they
//! are a check of the table's steps as two ends make them, not of what the
//! program does with its rings.
//!
//! A take that finds its ring empty needs a query, `A[] not
//! P.<location>_<channel>_empty`. The C hangs there, and at its priority
//! nothing below it runs again; in the model the PD stops and the others go
//! on, so `A[] not deadlock` need not see it.
//!
//! ## What the model leaves out
//!
//! - As any ring, one of more than `MODEL_CAPACITY` slots has that many in
//!   the model, and its indices wrap accordingly.
//! - `notified` runs for every notification, and tests the ring arms each
//!   time. A wake-up here counts the pending rings the PD receives on; a
//!   notification it has no arm for where it waits is not an invocation.
//! - The steps interleave one at a time, which is one core. Pancake has no
//!   fences, so two cores can each miss the other's store.

use std::collections::{BTreeSet, HashSet};

use crate::base::{ChanId, Endpoint, IdVec};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location as LocationId};
use crate::ccfg::ready::{join, reads};
use crate::ccfg::steps::{
    Access, Close, End, Gives, Op, Seen, Step, Stored, Word, ASK, READY, SEND, TAKE,
};
use crate::ccfg::Ring;
use crate::tast::{self, Comm, Event, ProgramView};

use super::automaton::{fresh_name, location_id, Automaton, Graph};
use super::func::Func;
use super::queue::{self, AWAKE};
use super::xta::{
    BinOp, DeclId, Declarator, Expr, Field, FieldInit, FnDecl, GlobalDecl, Initializer, Location,
    LocationKind, Param, ProcLocalDecl, Stmt, Transition, Type, TypeDef, TypeExpr, VarDecl,
};

/// A receiving PD's local: the invocations of `notified` still to come from
/// its last wake-up, this one included.
pub(super) const OWED: &str = "owed";

/// The other end's index of ring `c`, as this end last loaded it.
fn peer(c: &str) -> String {
    format!("peer_{c}")
}

/// Ring `c`'s flag, as its sender last loaded it.
fn flag(c: &str) -> String {
    format!("flag_{c}")
}

/// What the receiver's last look at ring `c` saw: `c.ready`, in a guard.
pub(super) fn seen(c: &str) -> String {
    format!("seen_{c}")
}

/// Whether a Pancake file works `chan`'s ring.
pub(super) fn worked(names: ProgramView<'_>, chan: ChanId) -> bool {
    names
        .chan(chan)
        .buffer
        .as_ref()
        .is_some_and(|b| b.by.is_some())
}

/// Whether the program is the receiver of a ring a Pancake file works: it
/// then waits by steps ([`Site::wait`]).
pub(super) fn waits(names: ProgramView<'_>) -> bool {
    names
        .ends()
        .any(|(chan, end, _)| end == Endpoint::Receiver && worked(names, chan))
}

/// `int name`.
fn int(name: &str) -> Param {
    Param::value(TypeExpr::plain(Type::Int), name)
}

/// `name(args)`.
fn apply(name: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        name: name.to_owned(),
        args,
    }
}

/// `q.name`.
fn of_q(name: &str) -> Expr {
    Expr::Field {
        base: Box::new(Expr::ident("q")),
        name: name.to_owned(),
    }
}

/// `cond ? then : els`.
fn either(cond: Expr, then: Expr, els: Expr) -> Expr {
    Expr::Ternary {
        cond: Box::new(cond),
        then: Box::new(then),
        els: Box::new(els),
    }
}

/// A function of `int`s, and a ring first if `ring`.
fn function(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> GlobalDecl {
    GlobalDecl::Fn(FnDecl {
        ret: TypeExpr::plain(Type::Int),
        name: name.to_owned(),
        params,
        body_vars: Vec::new(),
        body,
    })
}

/// The `ring` typedef, for rings of at most `cap` slots, and the functions
/// over it.
pub(super) fn decls(cap: u64) -> Vec<GlobalDecl> {
    let bounded = |lo: i128, hi: u64| {
        TypeExpr::plain(Type::BoundedInt {
            lo: Expr::Int(lo),
            hi: Expr::Int(hi.into()),
        })
    };
    let field = |ty, name: &str| Field {
        ty,
        ids: vec![Declarator::scalar(name.to_owned())],
    };
    let flag = || TypeExpr::plain(Type::Bool);
    let ring = || Param::value(TypeExpr::plain(Type::Named("ring".to_owned())), "q");
    let twice = Expr::binary(BinOp::Mul, Expr::Int(2), Expr::ident("n"));
    let (tail, head, index, n) = (
        Expr::ident("tail"),
        Expr::ident("head"),
        Expr::ident("index"),
        Expr::ident("n"),
    );
    let comment = |text: &str| GlobalDecl::Comment(text.to_owned());
    vec![
        comment("A ring a Pancake file works: its words, and for queries its count and"),
        comment("whether its sender is between its put and the end of its send."),
        GlobalDecl::Type(TypeDef {
            ty: TypeExpr::plain(Type::Struct(vec![
                field(bounded(0, cap), "length"),
                field(flag(), "signalled"),
                field(bounded(1, cap), "capacity"),
                field(bounded(0, 2 * cap - 1), "tail"),
                field(bounded(0, 2 * cap - 1), "head"),
                field(flag(), "sending"),
            ])),
            ids: vec![Declarator::scalar("ring".to_owned())],
        }),
        comment("The values between two indices, which run mod 2n."),
        function(
            "ring_count",
            vec![int("tail"), int("head"), int("n")],
            vec![Stmt::Return(Some(either(
                Expr::binary(BinOp::Ge, tail.clone(), head.clone()),
                Expr::binary(BinOp::Sub, tail.clone(), head.clone()),
                Expr::binary(
                    BinOp::Sub,
                    Expr::binary(BinOp::Add, tail, twice.clone()),
                    head,
                ),
            )))],
        ),
        comment("An index moved on by one."),
        function(
            "ring_next",
            vec![int("index"), int("n")],
            vec![Stmt::Return(Some(either(
                Expr::binary(
                    BinOp::Eq,
                    Expr::binary(BinOp::Add, index.clone(), Expr::Int(1)),
                    twice,
                ),
                Expr::Int(0),
                Expr::binary(BinOp::Add, index.clone(), Expr::Int(1)),
            )))],
        ),
        comment("The slot an index names."),
        function(
            "ring_slot",
            vec![int("index"), int("n")],
            vec![Stmt::Return(Some(either(
                Expr::binary(BinOp::Ge, index.clone(), n.clone()),
                Expr::binary(BinOp::Sub, index.clone(), n),
                index.clone(),
            )))],
        ),
        comment("An index as the other end loads it: the ring holds no more than its slots."),
        function(
            "ring_seen",
            vec![ring(), int("index")],
            vec![
                Stmt::Assert(Expr::binary(
                    BinOp::Le,
                    apply(
                        "ring_count",
                        vec![of_q("tail"), of_q("head"), of_q("capacity")],
                    ),
                    of_q("capacity"),
                )),
                Stmt::Return(Some(index.clone())),
            ],
        ),
        comment("What a step needs its end to have seen, where the end has no other step:"),
        comment("`index`, the other end's as last loaded, as it is."),
        function(
            "ring_needs",
            vec![Param::value(flag(), "seen"), int("index")],
            vec![Stmt::Assert(Expr::ident("seen")), Stmt::Return(Some(index))],
        ),
    ]
}

/// `ring q_c`, of `n` slots: empty, and asking to be notified.
pub(super) fn ring(c: &str, n: u64) -> GlobalDecl {
    let value = |e| FieldInit {
        name: None,
        value: Initializer::Expr(e),
    };
    GlobalDecl::Var(VarDecl {
        ty: TypeExpr::plain(Type::Named("ring".to_owned())),
        ids: vec![DeclId {
            decl: Declarator::scalar(queue::queue(c)),
            init: Some(Initializer::List(vec![
                value(Expr::Int(0)),
                value(Expr::Bool(false)),
                value(Expr::Int(n.into())),
                value(Expr::Int(0)),
                value(Expr::Int(0)),
                value(Expr::Bool(false)),
            ])),
        }],
    })
}

/// The worked rings whose `c.ready` the steps out of `l` test: looked at on
/// arriving ([`Site::looks`]).
pub(super) fn looked(names: ProgramView<'_>, ccfg: &Ccfg, l: LocationId) -> BTreeSet<ChanId> {
    let mut rings = BTreeSet::new();
    for g in ccfg
        .out_edges(l)
        .filter(|e| !e.blocks())
        .filter_map(|e| e.guard.as_ref())
    {
        reads(g, &mut rings);
    }
    rings.retain(|c| worked(names, *c));
    rings
}

/// The worked rings a guard on a wait reads, where it is no join: asked on,
/// the guard then decided on the answers.
fn answered(names: ProgramView<'_>, edge: &Edge) -> BTreeSet<ChanId> {
    let mut rings = BTreeSet::new();
    if let Some(g) = edge.guard.as_ref().filter(|g| join(g).is_none()) {
        reads(g, &mut rings);
    }
    rings.retain(|c| worked(names, *c));
    rings
}

/// A PD's locals for the worked rings it is an end of: each one's view,
/// what a look saw of it where a guard reads that, and [`OWED`] if it waits
/// on more than one ring.
pub(super) fn locals(
    names: ProgramView<'_>,
    graphs: &[&Ccfg],
    buffered: &queue::Buffered,
    rings: &IdVec<ChanId, Option<Ring>>,
) -> Vec<ProcLocalDecl> {
    let var = |ty, name: String, init| ProcLocalDecl::Var(VarDecl::single(ty, name, Some(init)));
    let bounded = |hi: u64| {
        TypeExpr::plain(Type::BoundedInt {
            lo: Expr::Int(0),
            hi: Expr::Int(hi.into()),
        })
    };
    let flag_ty = || TypeExpr::plain(Type::Bool);
    let mut out = Vec::new();
    if waits(names) && buffered.received.len() > 1 {
        out.push(var(
            bounded(buffered.received.len() as u64),
            OWED.to_owned(),
            Expr::Int(0),
        ));
    }
    let mut looks = BTreeSet::new();
    for ccfg in graphs {
        for edge in &ccfg.edges {
            if edge.blocks() {
                looks.extend(answered(names, edge));
            } else if let Some(g) = &edge.guard {
                reads(g, &mut looks);
            }
        }
    }
    for (chan, end, _) in names.ends() {
        let Some(ring) = rings[chan].as_ref().filter(|_| worked(names, chan)) else {
            continue;
        };
        let c = names.chan(chan).name.as_str();
        out.push(var(
            bounded(2 * queue::capacity(ring) - 1),
            peer(c),
            Expr::Int(0),
        ));
        match end {
            Endpoint::Sender => out.push(var(flag_ty(), flag(c), Expr::Bool(false))),
            Endpoint::Receiver if looks.contains(&chan) => {
                out.push(var(flag_ty(), seen(c), Expr::Bool(false)));
            }
            Endpoint::Receiver => {}
        }
    }
    out
}

/// What one end holds of a ring, by name.
struct View<'a> {
    /// The channel.
    chan: &'a str,
    /// The end.
    end: End,
}

impl View<'_> {
    fn q(&self) -> String {
        queue::queue(self.chan)
    }

    /// The field of this end's own index.
    fn own(&self) -> &'static str {
        index(self.end.index())
    }

    /// The values in the ring, by this end's own index and the other's as
    /// it last loaded it.
    fn count(&self) -> String {
        let (q, peer) = (self.q(), peer(self.chan));
        match self.end {
            End::Sender => format!("ring_count({q}.tail, {peer}, {q}.capacity)"),
            End::Receiver => format!("ring_count({peer}, {q}.head, {q}.capacity)"),
        }
    }

    /// `seen`, of this view.
    fn sees(&self, seen: Seen) -> String {
        let (q, count, flag) = (self.q(), self.count(), flag(self.chan));
        match seen {
            Seen::Room => format!("{count} < {q}.capacity"),
            Seen::Full => format!("{count} == {q}.capacity"),
            Seen::Value => format!("{count} > 0"),
            Seen::Empty => format!("{count} == 0"),
            Seen::Request => format!("!{flag}"),
            Seen::NoRequest => flag,
        }
    }

    /// The slot this end's own index names.
    fn slot(&self) -> String {
        let q = self.q();
        format!(
            "{}[ring_slot({q}.{}, {q}.capacity)]",
            queue::values(self.chan),
            self.own()
        )
    }
}

/// The field an index is.
fn index(word: Word) -> &'static str {
    match word {
        Word::Tail => "tail",
        Word::Head => "head",
        Word::Flag | Word::Slot => unreachable!("an index is the tail or the head"),
    }
}

/// How a call goes on from where it ends.
#[derive(Clone)]
struct Way {
    /// Only when this holds.
    guard: Option<String>,
    /// Where the PD goes on.
    target: String,
    /// What it does with what the call gave.
    update: Vec<String>,
    /// A step of its own, not part of the store before it: the notify.
    own: bool,
    /// The view stays, for the take of the same receive.
    keep: bool,
}

impl Way {
    fn to(target: &str) -> Self {
        Way {
            guard: None,
            target: target.to_owned(),
            update: Vec::new(),
            own: false,
            keep: false,
        }
    }

    fn doing(mut self, update: String) -> Self {
        self.update.push(update);
        self
    }

    fn keeping(mut self, keep: bool) -> Self {
        self.keep = keep;
        self
    }
}

/// `a && b`, of those there are.
fn both(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (Some(a), Some(b)) => Some(format!("({a}) && ({b})")),
        (a, b) => a.or(b),
    }
}

/// One call of an [`Op`] on a ring.
struct Call<'a> {
    op: &'static Op,
    view: View<'a>,
    /// Where the PD is when it calls.
    source: &'a str,
    /// The guard of its first step.
    entry: Option<String>,
    /// The display name its locations' names start with.
    base: &'a str,
    /// The value a send stores, or the variable a take loads into.
    value: Option<&'a str>,
}

impl Call<'_> {
    /// What `step` does, as an update.
    fn access(&self, step: &Step) -> Vec<String> {
        let (q, c) = (self.view.q(), self.view.chan);
        match (step.word, step.access) {
            // Its own index: only this end stores it, so the model reads it
            // off the ring where it is used.
            (word, Access::Load) if word == step.end.index() => Vec::new(),
            (word @ (Word::Tail | Word::Head), Access::Load) => {
                vec![format!("{} = ring_seen({q}, {q}.{})", peer(c), index(word))]
            }
            (Word::Flag, Access::Load) => vec![format!("{} = {q}.signalled", flag(c))],
            (Word::Slot, Access::Load) => self
                .value
                .map(|x| format!("{x} = {}", self.view.slot()))
                .into_iter()
                .collect(),
            (Word::Slot, Access::Store(Stored::Sent)) => self
                .value
                .map(|v| format!("{} = {v}", self.view.slot()))
                .into_iter()
                .collect(),
            (word @ (Word::Tail | Word::Head), Access::Store(Stored::Next)) => {
                let own = index(word);
                let moved = format!("{q}.{own} = ring_next({q}.{own}, {q}.capacity)");
                match step.end {
                    End::Sender => vec![
                        moved,
                        format!("{q}.length = {q}.length + 1"),
                        format!("{q}.sending = true"),
                    ],
                    End::Receiver => vec![moved, format!("{q}.length = {q}.length - 1")],
                }
            }
            (Word::Flag, Access::Store(Stored::Flag(v))) => {
                vec![format!("{q}.signalled = {}", v != 0)]
            }
            (word, access) => unreachable!("the table has no {access:?} of {word:?}"),
        }
    }

    /// `need` as an obligation: asserted, the view as it is.
    fn obliged(&self, need: Seen) -> String {
        let peer = peer(self.view.chan);
        format!("{peer} = ring_needs({}, {peer})", self.view.sees(need))
    }

    /// What the call clears where it ends at `close`: its locals, and
    /// `sending` after a put.
    fn clears(&self, close: &Close, keep: bool) -> Vec<String> {
        let run = self.op.run(close);
        let (q, c) = (self.view.q(), self.view.chan);
        let mut out = Vec::new();
        let put = Access::Store(Stored::Next);
        if run.iter().any(|s| s.end == End::Sender && s.access == put) {
            out.push(format!("{q}.sending = false"));
        }
        if !keep {
            out.push(format!("{} = 0", peer(c)));
        }
        if run
            .iter()
            .any(|s| s.word == Word::Flag && s.access == Access::Load)
        {
            out.push(format!("{} = false", flag(c)));
        }
        out
    }
}

/// A guard's conjunct on a wait, or the receive's own look.
enum Test<'e> {
    /// `c.ready` in a join, or the receive itself: an ask.
    Ask(ChanId),
    /// A guard that is no join.
    Holds(&'e tast::Expr),
}

/// One graph of a PD's template, as it is printed: where the locations and
/// transitions of its worked rings go.
pub(super) struct Site<'a, 'p> {
    pub(super) pd: &'a str,
    pub(super) graph: Graph,
    pub(super) names: ProgramView<'p>,
    pub(super) func: &'a Func<'p>,
    pub(super) buffered: &'a queue::Buffered,
    /// The names taken in the template.
    pub(super) seen: &'a mut HashSet<String>,
    pub(super) out: &'a mut Automaton,
}

impl Site<'_, '_> {
    /// A new location named `base`, or `base_<n>`: its id.
    fn location(&mut self, base: &str) -> String {
        let name = fresh_name(base, self.seen);
        let id = format!("{}_{}_{name}", self.pd, self.graph.tag());
        self.out.locations.push(Location {
            id: id.clone(),
            name,
            invariant: None,
            kind: if self.graph == Graph::Init {
                LocationKind::Committed
            } else {
                LocationKind::Urgent
            },
        });
        id
    }

    /// The display name of location `id`.
    pub(super) fn name(&self, id: &str) -> String {
        self.out
            .locations
            .iter()
            .find(|l| l.id == id)
            .map_or_else(|| id.to_owned(), |l| l.name.clone())
    }

    fn transition(&mut self, source: &str, target: &str, guard: Option<String>, update: &[String]) {
        self.out.transitions.push(Transition {
            source: source.to_owned(),
            target: target.to_owned(),
            select: None,
            guard,
            sync: None,
            update: (!update.is_empty()).then(|| update.join(", ")),
        });
    }

    /// One call, from its first step: each place it ends goes on as `to`
    /// says.
    fn call(&mut self, call: &Call<'_>, to: &dyn Fn(&Close) -> Vec<Way>) {
        let first = call.op.first();
        let update = call.op.needs.map(|n| call.obliged(n));
        self.step(
            call,
            first,
            call.source,
            call.entry.clone(),
            update.into_iter().collect(),
            to,
        );
    }

    /// The transition out of `at` that makes `step`, under `guard` and
    /// after `update`, and all of the call that follows it.
    fn step(
        &mut self,
        call: &Call<'_>,
        step: &'static Step,
        at: &str,
        guard: Option<String>,
        mut update: Vec<String>,
        to: &dyn Fn(&Close) -> Vec<Way>,
    ) {
        update.extend(call.access(step));
        let next: Vec<&'static Step> = call.op.next(step).collect();
        let ends: Vec<&Close> = call.op.ends(step).collect();
        // The call ends here whatever was seen, and not by a step of its
        // own: in this transition.
        if let ([], [close]) = (next.as_slice(), ends.as_slice()) {
            let ways = to(close);
            if close.seen.is_none() && ways.iter().all(|w| !w.own) {
                for way in ways {
                    let mut all = update.clone();
                    all.extend(way.update);
                    all.extend(call.clears(close, way.keep));
                    self.transition(at, &way.target, both(guard.clone(), way.guard), &all);
                }
                return;
            }
        }
        let here = self.location(&format!("{}_{}_{}", call.base, call.view.chan, step.name));
        self.transition(at, &here, guard, &update);
        let choice = next.len() + ends.len() > 1;
        for close in ends {
            let seen = close.seen.map(|s| call.view.sees(s));
            for way in to(close) {
                let mut all = way.update;
                all.extend(call.clears(close, way.keep));
                self.transition(&here, &way.target, both(seen.clone(), way.guard), &all);
            }
        }
        for s in next {
            let (guard, update) = match s.needs {
                Some(need) if choice => (Some(call.view.sees(need)), Vec::new()),
                Some(need) => (None, vec![call.obliged(need)]),
                None => (None, Vec::new()),
            };
            self.step(call, s, &here, guard, update, to);
        }
    }
}

impl Site<'_, '_> {
    /// `c!v` on a worked ring, out of `source` under `guard`: the send's
    /// steps, then the notify if it claimed the receiver's request, as the
    /// C notifies on 2.
    pub(super) fn send(
        &mut self,
        source: &str,
        guard: Option<String>,
        chan: ChanId,
        value: Option<&str>,
        target: &str,
    ) {
        let c = self.names.chan(chan).name.as_str();
        let base = self.name(source);
        let call = Call {
            op: &SEND,
            view: View {
                chan: c,
                end: End::Sender,
            },
            source,
            entry: guard,
            base: &base,
            value,
        };
        let notify = format!("{} = true", queue::pend(c));
        self.call(&call, &|close| {
            let mut way = Way::to(target);
            if close.gives == Gives::Word(2) {
                way.own = true;
                way.update.push(notify.clone());
            }
            vec![way]
        });
    }

    /// An ask on worked ring `chan` out of `at`, under `guard`: `yes` with a
    /// value seen, any of `no` with the request stored on an empty ring.
    fn ask(
        &mut self,
        (at, base): (&str, &str),
        guard: Option<String>,
        chan: ChanId,
        yes: &Way,
        no: &[Way],
    ) {
        let c = self.names.chan(chan).name.as_str();
        let call = Call {
            op: &ASK,
            view: View {
                chan: c,
                end: End::Receiver,
            },
            source: at,
            entry: guard,
            base,
            value: None,
        };
        // As the C tests it: 0 is no.
        self.call(&call, &|close| {
            if close.gives == Gives::Word(0) {
                no.to_vec()
            } else {
                vec![yes.clone()]
            }
        });
    }

    /// The ask of filib's ring `chan`, in one step: it holds a value, or
    /// the request is stored.
    fn asked(&mut self, at: &str, guard: Option<&str>, chan: ChanId, yes: &Way, no: &[Way]) {
        let c = self.names.chan(chan).name.as_str();
        let q = queue::queue(c);
        let entry = guard.map(str::to_owned);
        self.transition(
            at,
            &yes.target,
            both(entry.clone(), Some(queue::ready(c))),
            &yes.update,
        );
        let empty = both(entry, Some(format!("{q}.length == 0")));
        for way in no {
            let mut update = vec![format!("{q}.signalled = false")];
            update.extend(way.update.iter().cloned());
            self.transition(
                at,
                &way.target,
                both(empty.clone(), way.guard.clone()),
                &update,
            );
        }
    }

    /// The take that follows a look which saw a value, out of `at`: of a
    /// worked ring its steps, of filib's one step.
    fn taken(&mut self, at: &str, base: &str, chan: ChanId, binder: Option<&str>, target: &str) {
        let c = self.names.chan(chan).name.as_str();
        if !worked(self.names, chan) {
            let n = self.buffered.capacity.get(&chan).copied().unwrap_or(0);
            let (_, update) = queue::recv(c, None, binder, n);
            self.transition(at, target, None, &[update]);
            return;
        }
        let call = Call {
            op: &TAKE,
            view: View {
                chan: c,
                end: End::Receiver,
            },
            source: at,
            entry: None,
            base,
            value: binder,
        };
        self.call(&call, &|_| vec![Way::to(target)]);
    }

    /// A take on a worked ring (`ccfg/ready.rs`), out of `source` under
    /// `guard`: an ask, then the take; a ring found empty ends where the C
    /// hangs, in a location nothing leaves.
    pub(super) fn take(
        &mut self,
        source: &str,
        guard: Option<String>,
        chan: ChanId,
        binder: Option<&str>,
        target: &str,
    ) {
        let base = self.name(source);
        let c = self.names.chan(chan).name.clone();
        let value = self.location(&format!("{base}_{c}_seen"));
        let empty = self.location(&format!("{base}_{c}_empty"));
        self.ask(
            (source, &base),
            guard,
            chan,
            &Way::to(&value).keeping(true),
            &[Way::to(&empty)],
        );
        self.taken(&value, &base, chan, binder, target);
    }

    /// The looks a location's steps test, on arriving at `source`: one
    /// `ready` for each of `rings`, what it saw kept for the guards. The
    /// steps then leave from the location returned, and [`unseen`] says
    /// what each clears.
    pub(super) fn looks(&mut self, source: &str, rings: &BTreeSet<ChanId>) -> String {
        let base = self.name(source);
        let arrived = self.location(&format!("{base}_seen"));
        let mut at = source.to_owned();
        for (i, chan) in rings.iter().enumerate() {
            let c = self.names.chan(*chan).name.as_str();
            let next = if i + 1 == rings.len() {
                arrived.clone()
            } else {
                self.location(&format!("{base}_{c}_seen"))
            };
            let view = View {
                chan: c,
                end: End::Receiver,
            };
            let saw = format!("{} = {}", seen(c), view.sees(Seen::Value));
            let call = Call {
                op: &READY,
                view,
                source: &at,
                entry: None,
                base: &base,
                value: None,
            };
            self.call(&call, &|_| vec![Way::to(&next).doing(saw.clone())]);
            at = next;
        }
        arrived
    }

    /// The arms' tests out of `at`, where the PD waits (`base` its location's
    /// name), in edge order, as the C's `notified` tests them: for each arm
    /// its guard's asks and then the receive's own, the take after the last.
    /// A failed test goes to the next arm; after the last arm the
    /// invocation ends, and the PD sleeps unless one more is owed
    /// ([`OWED`]). With `wakes`, a pending notification wakes it.
    pub(super) fn wait(&mut self, at: &str, base: &str, arms: &[&Edge], wakes: bool) {
        let counted = self.buffered.received.len() > 1;
        let end: Vec<Way> = if counted {
            vec![
                Way {
                    guard: Some(format!("{OWED} > 1")),
                    ..Way::to(at).doing(format!("{OWED} = {OWED} - 1"))
                },
                Way {
                    guard: Some(format!("{OWED} <= 1")),
                    ..Way::to(at)
                        .doing(format!("{OWED} = 0"))
                        .doing(format!("{AWAKE} = false"))
                },
            ]
        } else {
            vec![Way::to(at).doing(format!("{AWAKE} = false"))]
        };
        let mut start = at.to_owned();
        for (i, arm) in arms.iter().enumerate() {
            let Some(chan) = queue::receives(self.names, arm) else {
                continue;
            };
            let fail = if i + 1 == arms.len() {
                end.clone()
            } else {
                vec![Way::to(&self.location(&format!("{base}_arm{}", i + 2)))]
            };
            let mut tests = Vec::new();
            match arm.guard.as_ref().map(|g| (g, join(g))) {
                Some((_, Some(rings))) => tests.extend(rings.into_iter().map(Test::Ask)),
                Some((g, None)) => tests.push(Test::Holds(g)),
                None => {}
            }
            tests.push(Test::Ask(chan));
            let mut here = start.clone();
            for (k, test) in tests.iter().enumerate() {
                let last = k + 1 == tests.len();
                here = match test {
                    Test::Ask(ring) => self.test(&here, at, base, *ring, last, &fail),
                    Test::Holds(g) => self.holds(&here, at, base, arm, g, &fail),
                };
            }
            let target = location_id(self.pd, self.graph, arm.target);
            self.taken(&here, base, chan, binder(self.names, arm), &target);
            start.clone_from(&fail[0].target);
        }
        if wakes {
            self.wake(at, counted);
        }
    }

    /// One ask of `ring` out of `here`, a test of an arm of the wait at
    /// `at`: where the PD is with a value seen.
    fn test(
        &mut self,
        here: &str,
        at: &str,
        base: &str,
        ring: ChanId,
        keep: bool,
        fail: &[Way],
    ) -> String {
        let c = self.names.chan(ring).name.clone();
        let next = self.location(&format!("{base}_{c}_seen"));
        let entry = (here == at).then_some(AWAKE);
        let yes = Way::to(&next).keeping(keep);
        if worked(self.names, ring) {
            self.ask((here, base), entry.map(str::to_owned), ring, &yes, fail);
        } else {
            self.asked(here, entry, ring, &yes, fail);
        }
        next
    }

    /// A guard that is no join, out of `here`: an ask on each ring it
    /// reads, then the guard on the answers. Where the PD is if it holds.
    fn holds(
        &mut self,
        here: &str,
        at: &str,
        base: &str,
        arm: &Edge,
        g: &tast::Expr,
        fail: &[Way],
    ) -> String {
        let mut rings = BTreeSet::new();
        reads(g, &mut rings);
        let mut here = here.to_owned();
        let mut clear = Vec::new();
        for ring in rings {
            let c = self.names.chan(ring).name.clone();
            let next = self.location(&format!("{base}_{c}_seen"));
            let entry = (here == at).then_some(AWAKE);
            if worked(self.names, ring) {
                let answer = |saw: bool| Way::to(&next).doing(format!("{} = {saw}", seen(&c)));
                self.ask(
                    (&here, base),
                    entry.map(str::to_owned),
                    ring,
                    &answer(true),
                    &[answer(false)],
                );
                clear.push(format!("{} = false", seen(&c)));
            } else {
                self.asked(&here, entry, ring, &Way::to(&next), &[Way::to(&next)]);
            }
            here = next;
        }
        let entry = (here == at).then(|| AWAKE.to_owned());
        let holds = self.func.seen_guard(self.names, arm.process, g);
        let next = self.location(&format!("{base}_guard"));
        self.transition(
            &here,
            &next,
            both(entry.clone(), Some(holds.clone())),
            &clear,
        );
        let fails = both(entry, Some(format!("!({holds})")));
        for way in fail {
            let mut update = clear.clone();
            update.extend(way.update.iter().cloned());
            self.transition(
                &here,
                &way.target,
                both(fails.clone(), way.guard.clone()),
                &update,
            );
        }
        next
    }

    /// A pending notification on a ring the PD receives on wakes it where
    /// it sleeps, at `at`: one kernel receive takes them all, and
    /// `notified` then runs once for each.
    fn wake(&mut self, at: &str, counted: bool) {
        let pending: Vec<String> = self
            .buffered
            .received
            .iter()
            .map(|c| queue::pend(&self.names.chan(*c).name))
            .collect();
        let mut update = vec![format!("{AWAKE} = true")];
        if counted {
            let count: Vec<String> = pending.iter().map(|p| format!("({p} ? 1 : 0)")).collect();
            update.push(format!("{OWED} = {}", count.join(" + ")));
        }
        update.extend(pending.iter().map(|p| format!("{p} = false")));
        self.transition(
            at,
            at,
            Some(format!("!{AWAKE} && ({})", pending.join(" || "))),
            &update,
        );
    }
}

/// The variable `edge`'s receive binds, by name.
pub(super) fn binder<'p>(names: ProgramView<'p>, edge: &Edge) -> Option<&'p str> {
    let Some(Label::Event(Event::Comm(Comm::Recv { binder, .. }))) = &edge.label else {
        return None;
    };
    binder.map(|b| {
        names.body().processes[edge.process].body_vars[b]
            .name
            .as_str()
    })
}

/// What a step out of a location clears of the looks made on arriving
/// there.
pub(super) fn unseen(names: ProgramView<'_>, rings: &BTreeSet<ChanId>) -> Vec<String> {
    rings
        .iter()
        .map(|c| format!("{} = false", seen(&names.chan(*c).name)))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::ccfg::build as build_ccfg;
    use crate::ccfg::steps::{Close, Op, Step, ASK, READY, R_HEAD, SEND, TAKE};
    use crate::foreign::contract::ContractTable;
    use crate::tast::env::built;
    use crate::xta_backend::model::transpile;

    const FIS: &str = "
        MemoryRegion qa(0x1000);
        MemoryRegion qb(0x1000);
        MemoryRegion qd(0x1000);
        ProtectionDomain tx(100);
        ProtectionDomain rx(99);
        Chan a = tx --> rx via qa<uint8, 2> by \"ring.pnk\";
        Chan b = tx --> rx via qb<uint8, 1> by \"ring.pnk\";
        Chan d = tx --> rx via qd<uint8, 2>;
        System = tx ||| rx;
    ";

    const TX: &str = "
        @bind(microkit.init)
        proc Init() { a!1 -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";

    const IDLE: &str = "
        @bind(microkit.init)
        proc Init() { Skip; }
    ";

    /// The model of `tx` and `rx`, as text.
    fn model(rx: &str) -> String {
        let rx = format!("{rx}\n{IDLE}");
        let (tast, _) = built(FIS, &[("tx", TX), ("rx", &rx)]).expect("builds");
        let ccfg = build_ccfg(&tast).expect("builds the ccfg");
        transpile(&tast, &ccfg, &ContractTable::default()).to_string()
    }

    /// The transitions of `process`: source, target and labels.
    fn transitions(model: &str, process: &str) -> Vec<(String, String, String)> {
        let (_, rest) = model
            .split_once(&format!("process {process}() {{"))
            .expect("the process");
        let (_, rest) = rest.split_once("trans\n").expect("its transitions");
        let (trans, _) = rest.split_once("\n}\n").expect("its end");
        trans
            .lines()
            .map(|line| {
                let line = line.trim().trim_end_matches([',', ';']);
                let (ends, labels) = line.split_once(" {").expect("labels");
                let (source, target) = ends.split_once(" -> ").expect("an edge");
                (source.to_owned(), target.to_owned(), labels.to_owned())
            })
            .collect()
    }

    /// The labels of the transitions from `source` to `target`.
    fn labels<'a>(ts: &'a [(String, String, String)], source: &str, target: &str) -> Vec<&'a str> {
        ts.iter()
            .filter(|(s, t, _)| s == source && t == target)
            .map(|(_, _, l)| l.as_str())
            .collect()
    }

    /// The run of `op` that ends at `close` is a path from `source` to
    /// `target`: a transition into a location for each step, named as
    /// `name` says, the last step's going to `target` if the call ends in
    /// it.
    fn follows(
        ts: &[(String, String, String)],
        (op, close): (&Op, &Close),
        source: &str,
        name: &dyn Fn(&Step) -> String,
        target: &str,
    ) {
        let run = op.run(close);
        let mut at = source.to_owned();
        for (i, step) in run.iter().enumerate() {
            let next = name(step);
            if labels(ts, &at, &next).is_empty() {
                assert_eq!(i + 1, run.len(), "{at} -> {next}");
                assert!(!labels(ts, &at, target).is_empty(), "{at} -> {target}");
                return;
            }
            at = next;
        }
        assert!(!labels(ts, &at, target).is_empty(), "{at} -> {target}");
    }

    /// A send in the model is the table's steps, in the table's order,
    /// wherever it ends.
    #[test]
    fn a_send_is_the_table_s_steps_in_order() {
        let model = model("@bind(microkit.notified)\nproc Notified() { a?x -> Notified(); }");
        let ts = transitions(&model, "Tx");
        for close in SEND.closes {
            follows(
                &ts,
                (&SEND, close),
                "Init",
                &|step| format!("Init_a_{}", step.name),
                "init_exit",
            );
        }
        assert_eq!(
            ts.iter()
                .filter(|(_, t, _)| t.starts_with("Init_a_"))
                .count(),
            SEND.steps.len()
        );
    }

    /// The claim stores the flag; the notify is the step after it, and
    /// only a send that claimed notifies.
    #[test]
    fn the_notify_is_a_step_after_the_claim() {
        let model = model("@bind(microkit.notified)\nproc Notified() { a?x -> Notified(); }");
        let ts = transitions(&model, "Tx");
        let claim = labels(&ts, "Init_a_s_flag", "Init_a_s_claim");
        assert_eq!(claim, [" guard !flag_a; assign q_a.signalled = true; }"]);
        let notify = labels(&ts, "Init_a_s_claim", "init_exit");
        assert_eq!(notify.len(), 1);
        assert!(
            notify[0].contains("assign pend_a = true, q_a.sending = false"),
            "{notify:?}"
        );
        let pending = ts.iter().filter(|(_, _, l)| l.contains("pend_a = true"));
        assert_eq!(pending.count(), 1);
    }

    /// A receive the PD waits on is an ask and then a take; an ask that
    /// finds the ring empty, its request stored, ends the invocation.
    #[test]
    fn a_wait_asks_and_then_takes() {
        let model = model("@bind(microkit.notified)\nproc Notified() { a?x -> Notified(); }");
        let ts = transitions(&model, "Rx");
        let asked = |step: &Step| format!("Notified_a_{}", step.name);
        for close in ASK.closes {
            let target = if close.seen == Some(super::Seen::Empty) {
                "Notified"
            } else {
                "Notified_a_seen"
            };
            follows(&ts, (&ASK, close), "Notified", &asked, target);
        }
        let taken = |step: &Step| {
            let again = if step == &R_HEAD { "_2" } else { "" };
            format!("Notified_a_{}{again}", step.name)
        };
        follows(
            &ts,
            (&TAKE, &TAKE.closes[0]),
            "Notified_a_seen",
            &taken,
            "Notified",
        );
        let first = labels(&ts, "Notified", "Notified_a_r_head");
        assert_eq!(first, [" guard awake; }"]);
        let sleeps = labels(&ts, "Notified_a_r_again", "Notified");
        assert_eq!(sleeps.len(), 1);
        assert!(
            sleeps[0].contains("assign awake = false, peer_a = 0"),
            "{sleeps:?}"
        );
        // One ring to wait on: one invocation for each wake-up.
        assert!(!model.contains(super::OWED), "{model}");
    }

    /// A join asks on each ring of its guard in the order written, then
    /// the receive asks again and takes; the receive after it is a take,
    /// which can end with its ring empty.
    #[test]
    fn a_join_asks_each_ring_in_order() {
        let model = model(
            "@bind(microkit.notified)\n\
             proc Notified() { [a.ready && b.ready] a?x -> b?y -> Notified(); }",
        );
        let ts = transitions(&model, "Rx");
        let order = [
            ("Notified", "Notified_a_r_head"),
            ("Notified_a_seen", "Notified_b_r_head"),
            ("Notified_b_seen", "Notified_a_r_head_2"),
            ("Notified_a_seen_2", "Notified_a_r_head_3"),
            ("Notified_a_r_slot", "L2"),
            ("L2", "L2_b_r_head"),
            ("L2_b_r_again", "L2_b_empty"),
            ("L2_b_r_slot", "Notified"),
        ];
        for (source, target) in order {
            assert_eq!(labels(&ts, source, target).len(), 1, "{source} -> {target}");
        }
        assert!(ts.iter().all(|(s, _, _)| s != "L2_b_empty"));
        // What the first asks saw is not kept; what the receive's own ask
        // saw is, for its take.
        assert!(labels(&ts, "Notified_a_r_tail", "Notified_a_seen")[0].contains("peer_a = 0"));
        assert!(!labels(&ts, "Notified_a_r_tail_2", "Notified_a_seen_2")[0].contains("peer_a = 0"));
    }

    /// Two rings to wait on: a wake-up counts the notifications it takes,
    /// and the arms are tested once for each before the PD sleeps.
    #[test]
    fn a_wake_up_owes_an_invocation_for_each_notification() {
        let model = model(
            "@bind(microkit.notified)\n\
             proc Notified() { [a.ready && b.ready] a?x -> b?y -> Notified(); }",
        );
        assert!(model.contains("int[0, 2] owed = 0;"), "{model}");
        let ts = transitions(&model, "Rx");
        let wake = labels(&ts, "Notified", "Notified");
        assert_eq!(
            wake,
            [" guard !awake && (pend_a || pend_b); assign awake = true, \
              owed = (pend_a ? 1 : 0) + (pend_b ? 1 : 0), pend_a = false, pend_b = false; }"]
        );
        let ends = labels(&ts, "Notified_a_r_again", "Notified");
        assert_eq!(ends.len(), 2, "{ends:?}");
        assert!(ends[0].contains("&& (owed > 1); assign owed = owed - 1, peer_a = 0"));
        assert!(ends[1].contains("&& (owed <= 1); assign owed = 0, awake = false, peer_a = 0"));
    }

    /// `c.ready` in a step's guard is one look on arriving, and the guard
    /// is on what the look saw, which the step clears as it leaves.
    #[test]
    fn a_step_s_guard_is_on_what_a_look_saw() {
        let model = model(
            "@bind(microkit.notified)\n\
             proc Notified() { a?x -> Rest(); }\n\
             proc Rest() { [b.ready] b?y -> Skip [] [!b.ready] Skip; }",
        );
        assert!(model.contains("bool seen_b = false;"), "{model}");
        let ts = transitions(&model, "Rx");
        let look = |step: &Step| format!("Rest_b_{}", step.name);
        follows(&ts, (&READY, &READY.closes[0]), "Rest", &look, "Rest_seen");
        let saw = labels(&ts, "Rest_b_r_head", "Rest_seen");
        assert_eq!(
            saw,
            [" assign peer_b = ring_seen(q_b, q_b.tail), \
              seen_b = ring_count(peer_b, q_b.head, q_b.capacity) > 0, peer_b = 0; }"]
        );
        // The take, and the step that goes on without one.
        let take = labels(&ts, "Rest_seen", "Rest_b_r_head_2");
        assert_eq!(take, [" guard seen_b; assign seen_b = false; }"]);
        let skip = labels(&ts, "Rest_seen", "Exit");
        assert_eq!(skip, [" guard !(seen_b); assign seen_b = false; }"]);
        assert!(ts
            .iter()
            .all(|(s, t, _)| s != "Rest" || t == "Rest_b_r_head"));
    }

    /// A guard that is no join is decided on what an ask of each ring it
    /// reads answered; either answer goes on to the guard.
    #[test]
    fn a_guard_that_is_no_join_asks_on_the_rings_it_reads() {
        let model = model(
            "n: uint8;\n\
             evt count: n = n + 1;\n\
             @bind(microkit.notified)\n\
             proc Notified() { [n < 3 && b.ready] a?x -> count -> Notified(); }",
        );
        let ts = transitions(&model, "Rx");
        let answers = labels(&ts, "Notified_b_r_again", "Notified_b_seen");
        assert_eq!(answers.len(), 2, "{answers:?}");
        assert!(answers[0].contains("assign seen_b = false, peer_b = 0"));
        assert!(answers[1].contains("assign q_b.signalled = true, seen_b = true, peer_b = 0"));
        let holds = labels(&ts, "Notified_b_seen", "Notified_guard");
        assert_eq!(
            holds,
            [" guard ((n) < (3)) && (seen_b); assign seen_b = false; }"]
        );
        let fails = labels(&ts, "Notified_b_seen", "Notified");
        assert_eq!(
            fails,
            [" guard !(((n) < (3)) && (seen_b)); assign seen_b = false, awake = false; }"]
        );
        // The receive's own ask, and its take, follow the guard.
        assert_eq!(labels(&ts, "Notified_guard", "Notified_a_r_head").len(), 1);
        assert_eq!(labels(&ts, "Notified_a_r_slot", "L2").len(), 1);
    }

    /// A head that waits on a ring of each kind: the Pancake ring's ask is
    /// its steps, filib's is one step, in the same chain of tests.
    #[test]
    fn a_head_waits_on_both_kinds_of_ring() {
        let model = model(
            "@bind(microkit.notified)\n\
             proc Notified() { a?x -> Notified() [] d?y -> Notified(); }",
        );
        assert!(model.contains("queue q_d = { 0, false, 2 };"), "{model}");
        assert!(
            model.contains("ring q_a = { 0, false, 2, 0, 0, false };"),
            "{model}"
        );
        let ts = transitions(&model, "Rx");
        // The first arm's failed ask goes on to the second arm.
        assert_eq!(labels(&ts, "Notified_a_r_again", "Notified_arm2").len(), 1);
        let yes = labels(&ts, "Notified_arm2", "Notified_d_seen");
        assert_eq!(yes, [" guard q_d.length > 0; }"]);
        let no = labels(&ts, "Notified_arm2", "Notified");
        assert_eq!(no.len(), 2, "{no:?}");
        assert!(no[1].contains("assign q_d.signalled = false, owed = 0, awake = false"));
        let take = labels(&ts, "Notified_d_seen", "Notified");
        assert_eq!(take.len(), 1);
        assert!(take[0].contains("y = q_d_val[0]") && take[0].contains("q_d.length - 1"));
    }
}
