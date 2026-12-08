//! A PD's template as an automaton: its entry points' graphs under the
//! platform's rules, `init` committed and once, `notified` urgent and
//! re-invoked from its exits, `protected` entered by a call (`call`). The
//! graphs share one template, so a location's id carries its graph's tag and
//! its name is unique in the template.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::ccfg::graph::{Ccfg, Edge, Label, Location as LocationId};
use crate::ccfg::system::Orchestration;
use crate::tast::{Comm, Event, ProgramView};

use super::edge::{silent, transpile_edge};
use super::func::Func;
use super::model::upper_camel;
use super::steps::{self, Site};
use super::xta::{Location, LocationKind, Transition, KEYWORDS};
use super::{call, queue};

/// The location graph of one template.
pub(super) struct Automaton {
    pub(super) locations: Vec<Location>,
    pub(super) init: String,
    pub(super) transitions: Vec<Transition>,
}

/// Which entry-point graph a location belongs to — the tag keeps the two
/// graphs' numbering (both head `0`, exit `1`) apart in one template.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Graph {
    Init,
    Notified,
    Protected,
}

impl Graph {
    pub(super) fn tag(self) -> &'static str {
        match self {
            Graph::Init => "init",
            Graph::Notified => "notified",
            Graph::Protected => "protected",
        }
    }
}

/// The two entry-point graphs under the platform's rules. MK-Init
/// (`fidus`'s `Boot`): `init` runs once — every location of its graph
/// is committed, so every constructor finishes before any notification —
/// and lands in `notified`'s head. MK-Restart (`GlobalState.invocation`):
/// an exit of `notified` ends the invocation, and the back-edge to its head
/// is the kernel re-invoking `notified`.
pub(super) fn handler(
    pd: &str,
    orchestration: &Orchestration,
    names: ProgramView<'_>,
    func: &Func<'_>,
    buffered: &queue::Buffered,
) -> Automaton {
    let mut seen = HashSet::new();
    let mut automaton = Automaton {
        locations: Vec::new(),
        init: location_id(pd, Graph::Init, orchestration.init.init),
        transitions: Vec::new(),
    };
    let notified_head = location_id(pd, Graph::Notified, orchestration.notified.init);

    transpile_graph(
        pd,
        Graph::Init,
        &orchestration.init,
        (names, func, buffered),
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.init.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Init, *exit),
            notified_head.clone(),
        ));
    }

    transpile_graph(
        pd,
        Graph::Notified,
        &orchestration.notified,
        (names, func, buffered),
        &mut seen,
        &mut automaton,
    );
    for exit in &orchestration.notified.exits {
        automaton.transitions.push(silent(
            location_id(pd, Graph::Notified, *exit),
            notified_head.clone(),
        ));
    }

    // `protected` (`call`): entered by a call at a resume point, its head
    // the answer, which goes back there; without one, the default answers.
    let points: Vec<String> = call::resume_points(&orchestration.notified)
        .into_iter()
        .map(|l| location_id(pd, Graph::Notified, l))
        .collect();
    let ret = call::ret(names.tenv, names.pd);
    if let Some(protected) = &orchestration.protected {
        transpile_graph(
            pd,
            Graph::Protected,
            protected,
            (names, func, buffered),
            &mut seen,
            &mut automaton,
        );
        let head = location_id(pd, Graph::Protected, protected.init);
        for exit in &protected.exits {
            automaton.transitions.push(silent(
                location_id(pd, Graph::Protected, *exit),
                head.clone(),
            ));
        }
        automaton
            .transitions
            .extend(call::calls(names, protected, &points, |l| {
                location_id(pd, Graph::Protected, l)
            }));
        automaton
            .transitions
            .extend(call::returns(&head, &ret, &points));
    } else {
        for (answer, transitions) in call::defaults(names, &ret, &points) {
            automaton.locations.push(Location {
                id: answer,
                name: fresh_name("answer", &mut seen),
                invariant: None,
                kind: LocationKind::Urgent,
            });
            automaton.transitions.extend(transitions);
        }
    }

    automaton
}

/// `base`, or `base_<n>` if a location of the template already has it.
pub(super) fn fresh_name(base: &str, seen: &mut HashSet<String>) -> String {
    let mut name = base.to_owned();
    let mut n = 1;
    while seen.contains(&name) {
        n += 1;
        name = format!("{base}_{n}");
    }
    seen.insert(name.clone());
    name
}

/// One graph's locations (in id order) and edges into `out`; in the
/// notified graph, each location with a buffered arm can park and wake.
///
/// A ring a Pancake file works goes through `steps`: its sends and takes
/// are steps, a location whose steps test it looks at it on arriving, and
/// its receiver waits by steps on every ring it receives on.
fn transpile_graph(
    pd: &str,
    graph: Graph,
    ccfg: &Ccfg,
    (names, func, buffered): (ProgramView<'_>, &Func<'_>, &queue::Buffered),
    seen: &mut HashSet<String>,
    out: &mut Automaton,
) {
    let mut ids: BTreeSet<LocationId> = BTreeSet::new();
    ids.insert(ccfg.init);
    ids.extend(ccfg.exits.iter().copied());
    for e in &ccfg.edges {
        ids.insert(e.src);
        ids.insert(e.target);
    }
    for &l in &ids {
        let raw = ccfg
            .names
            .get(&l)
            .map_or_else(|| format!("L{}", l.0), Clone::clone);
        out.locations.push(Location {
            id: location_id(pd, graph, l),
            name: location_name(graph, l, &raw, l == ccfg.init, seen),
            invariant: None,
            kind: if graph == Graph::Init {
                LocationKind::Committed
            } else {
                LocationKind::Urgent
            },
        });
    }
    let mut site = Site {
        pd,
        graph,
        names,
        func,
        buffered,
        seen,
        out,
    };
    // Where a location's edges leave from after its looks, and what each
    // clears of them.
    let mut after: BTreeMap<LocationId, (String, Vec<String>)> = BTreeMap::new();
    for &l in &ids {
        let rings = steps::looked(names, ccfg, l);
        if !rings.is_empty() {
            let arrived = site.looks(&location_id(pd, graph, l), &rings);
            after.insert(l, (arrived, steps::unseen(names, &rings)));
        }
    }
    for (i, e) in ccfg.edges.iter().enumerate() {
        // `protected`'s head receives are the calls (`call::calls`).
        if graph == Graph::Protected && e.src == ccfg.init {
            continue;
        }
        let first = site.out.transitions.len();
        transpile(&mut site, i, e);
        if let Some((arrived, clear)) = after.get(&e.src) {
            let source = location_id(pd, graph, e.src);
            let clear = clear.join(", ");
            for t in &mut site.out.transitions[first..] {
                if t.source == source {
                    t.source.clone_from(arrived);
                    t.update = Some(match t.update.take() {
                        Some(update) => format!("{update}, {clear}"),
                        None => clear.clone(),
                    });
                }
            }
        }
    }
    let received = &buffered.received;
    let waits = steps::waits(names);
    for &l in &ids {
        let arms = queue::buffered_arms(names, ccfg, l);
        if arms.is_empty() {
            continue;
        }
        let id = location_id(pd, graph, l);
        if waits {
            let base = site.name(&id);
            let at = after.get(&l).map_or(&id, |(arrived, _)| arrived);
            site.wait(at, &base, &arms, graph == Graph::Notified);
        } else if graph == Graph::Notified {
            site.out
                .transitions
                .extend(queue::park_and_wake(&id, &arms, names, func, received));
        }
    }
}

/// Edge `e`, the `i`th of its graph, into `site`: a `Sync` send as its call
/// and the wait for the answer, a send or a take on a ring a Pancake file
/// works as its steps, any other by [`transpile_edge`]. An arm of a wait by
/// steps is none here: [`Site::wait`] has them all.
fn transpile(site: &mut Site<'_, '_>, i: usize, e: &Edge) {
    let (pd, graph, names, func) = (site.pd, site.graph, site.names, site.func);
    let source = location_id(pd, graph, e.src);
    let target = location_id(pd, graph, e.target);
    let step_guard = || {
        e.guard
            .as_ref()
            .map(|g| func.seen_guard(names, e.process, g))
    };
    // A `Sync` send: the call, then a wait for the callee's return.
    if let Some(c) = call::send(names, func, e) {
        let wait = format!("{source}_call{i}");
        site.out.locations.push(Location {
            id: wait.clone(),
            name: fresh_name(&format!("call_{}", c.chan), site.seen),
            invariant: None,
            kind: LocationKind::Urgent,
        });
        site.out.transitions.push(Transition {
            source,
            target: wait.clone(),
            select: None,
            guard: step_guard(),
            sync: Some(format!("{}!", c.chan)),
            update: c.update,
        });
        site.out.transitions.push(Transition {
            source: wait,
            target,
            select: None,
            guard: None,
            sync: Some(format!("{}?", c.ret)),
            update: None,
        });
        return;
    }
    if steps::waits(names) && e.blocks() && queue::receives(names, e).is_some() {
        return;
    }
    match &e.label {
        Some(Label::Event(Event::Comm(Comm::Send { chan, expr, .. })))
            if steps::worked(names, *chan) =>
        {
            let value = expr.as_ref().map(|v| func.value(names, e.process, v));
            site.send(&source, step_guard(), *chan, value.as_deref(), &target);
        }
        Some(Label::Event(Event::Comm(Comm::Recv { chan, .. }))) if steps::worked(names, *chan) => {
            let binder = steps::binder(names, e);
            site.take(&source, step_guard(), *chan, binder, &target);
        }
        _ => {
            let buffered = site.buffered;
            site.out
                .transitions
                .extend(transpile_edge(pd, graph, e, (names, func, buffered)));
        }
    }
}

pub(super) fn location_id(pd: &str, graph: Graph, l: LocationId) -> String {
    format!("{pd}_{}_{}", graph.tag(), l.0)
}

/// The display name — what queries reference. The `notified` graph keeps
/// the Ccfg's names (`Notified`, `exit`, `L2`, a helper's name, `hang`);
/// the `init` graph prefixes its non-head names with `init_`. Names are
/// unique per template: a repeat gets its location number appended.
fn location_name(
    graph: Graph,
    l: LocationId,
    raw: &str,
    is_head: bool,
    seen: &mut HashSet<String>,
) -> String {
    let base = match graph {
        Graph::Init | Graph::Protected if !is_head => format!("{}_{raw}", graph.tag()),
        _ => uppaal_safe_location(raw),
    };
    let name = if seen.contains(&base) {
        format!("{base}_{}", l.0)
    } else {
        base
    };
    seen.insert(name.clone());
    name
}

/// A UPPAAL-safe location name: `proc init`'s head would otherwise be the
/// keyword `init`, and the Ccfg's exit the keyword `exit`.
fn uppaal_safe_location(name: &str) -> String {
    if KEYWORDS.contains(&name) {
        upper_camel(name)
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet, HashSet};

    use super::{handler, queue, Automaton, Func};

    use crate::base::{Idx, PdId};
    use crate::ccfg::build as build_ccfg;
    use crate::foreign::contract::ContractTable;
    use crate::tast::env::built;
    use crate::tast::ProgramView;
    use crate::xta_backend::xta::{LocationKind, Transition};

    const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

    /// The `pd` template's automaton for one program.
    fn automaton(fi: &str) -> Automaton {
        let (tast, _) = built(FIS, &[("pd", fi)]).expect("builds");
        let names = ProgramView::new(&tast, PdId::new(0));
        let ccfg = build_ccfg(&tast).expect("builds the ccfg");
        let orchestration = &ccfg.programs[PdId::new(0)];
        let no_contracts = ContractTable::default();
        let func = Func::new(&no_contracts);
        let none = queue::Buffered {
            received: BTreeSet::new(),
            capacity: BTreeMap::new(),
        };
        handler("pd", orchestration, names, &func, &none)
    }

    fn is_silent(t: &Transition) -> bool {
        t.guard.is_none() && t.sync.is_none() && t.update.is_none()
    }

    fn edges<'a>(a: &'a Automaton, source: &str, target: &str) -> Vec<&'a Transition> {
        a.transitions
            .iter()
            .filter(|t| t.source == source && t.target == target)
            .collect()
    }

    const LOOP: &str = "
        x: int;
        evt a: x = x + 1;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { a -> Skip; }
    ";

    #[test]
    fn init_exit_joins_notified_head() {
        let a = automaton(LOOP);
        assert_eq!(a.init, "pd_init_0");
        let join = edges(&a, "pd_init_1", "pd_notified_0");
        assert_eq!(join.len(), 1);
        assert!(is_silent(join[0]));
    }

    #[test]
    fn notified_exit_loops_to_head() {
        let a = automaton(LOOP);
        let fired = edges(&a, "pd_notified_0", "pd_notified_1");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].update.as_deref(), Some("a()"));
        let back = edges(&a, "pd_notified_1", "pd_notified_0");
        assert_eq!(back.len(), 1);
        assert!(is_silent(back[0]));
    }

    /// A reference to the entry process is a back-edge to its head, with
    /// no pass through the exit.
    #[test]
    fn notified_self_reference_loops_to_head() {
        let a = automaton(&LOOP.replace("a -> Skip;", "a -> Notified();"));
        let fired = edges(&a, "pd_notified_0", "pd_notified_0");
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].update.as_deref(), Some("a()"));
        assert!(edges(&a, "pd_notified_0", "pd_notified_1").is_empty());
    }

    #[test]
    fn init_locations_are_committed_notified_are_urgent() {
        let a = automaton(LOOP);
        for l in &a.locations {
            let kind = if l.id.starts_with("pd_init_") {
                LocationKind::Committed
            } else {
                LocationKind::Urgent
            };
            assert_eq!(l.kind, kind, "{}", l.id);
        }
    }

    #[test]
    fn init_and_notified_locations_do_not_collide() {
        let a = automaton(LOOP);
        let ids: HashSet<&str> = a.locations.iter().map(|l| l.id.as_str()).collect();
        let names: HashSet<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(ids.len(), a.locations.len());
        assert_eq!(names.len(), a.locations.len());
        for expected in ["Init", "init_exit", "Notified", "Exit"] {
            assert!(names.contains(expected), "missing {expected}: {names:?}");
        }
    }

    #[test]
    fn div_is_an_unlabelled_self_loop_on_hang() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Div; }
            ",
        );
        let hang = a
            .locations
            .iter()
            .find(|l| l.name == "hang")
            .expect("a hang location");
        let self_loop = edges(&a, &hang.id, &hang.id);
        assert_eq!(self_loop.len(), 1);
        assert!(is_silent(self_loop[0]));
        let into = a
            .transitions
            .iter()
            .filter(|t| t.target == hang.id && t.source != hang.id)
            .collect::<Vec<_>>();
        assert_eq!(into.len(), 1);
        assert!(is_silent(into[0]));
    }

    #[test]
    fn default_guard_keeps_lean_shape() {
        let a = automaton(
            "
            rounds: int;
            evt tally: rounds = rounds + 1;
            @bind(microkit.init)
            proc Init() { ball! -> Skip; }
            @bind(microkit.notified)
            proc Notified() {
                ball? -> tally -> Skip;
                [rounds < ROUNDS] ball! -> Notified()
             default Skip;
            }
            ",
        );
        // The guarded send loops to the head; the default ends at the exit.
        let serve = a
            .transitions
            .iter()
            .find(|t| t.target == "pd_notified_0" && t.sync.is_some())
            .expect("the guarded send");
        assert_eq!(serve.guard.as_deref(), Some("(rounds) < (ROUNDS)"));
        assert_eq!(serve.sync.as_deref(), Some("ball_to_peer_send!"));
        let to_exit: Vec<_> = a
            .transitions
            .iter()
            .filter(|t| t.target == "pd_notified_1")
            .collect();
        assert_eq!(to_exit.len(), 1, "{to_exit:?}");
        let fallthrough = to_exit[0];
        assert_eq!(
            fallthrough.guard.as_deref(),
            Some("!((((rounds) < (ROUNDS)) && (true)) || (false))")
        );
        assert!(fallthrough.update.is_none());
    }

    #[test]
    fn guarded_skip_is_a_guarded_silent_edge() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Skip; [x == 1] Skip; }
            ",
        );
        let to_exit = edges(&a, "pd_notified_2", "pd_notified_1");
        assert_eq!(to_exit.len(), 1);
        assert_eq!(to_exit[0].guard.as_deref(), Some("(x) == (1)"));
        assert!(to_exit[0].sync.is_none() && to_exit[0].update.is_none());
    }

    #[test]
    fn repeated_helper_names_are_disambiguated() {
        let a = automaton(
            "
            x: int;
            evt a: x = 1;
            evt b: x = 2;
            evt s: x = 3;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Step(); b -> Step(); }
            proc Step() { s -> Skip; }
            ",
        );
        let names: Vec<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
        let unique: HashSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
        assert!(names.contains(&"Step"), "{names:?}");
        assert_eq!(
            names.iter().filter(|n| n.starts_with("Step_")).count(),
            1,
            "{names:?}"
        );
    }
}
