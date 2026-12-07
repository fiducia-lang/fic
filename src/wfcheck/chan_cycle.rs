//! **Wf2** (`WellFormed.lean`'s `dependsOn`): no PD waits round a cycle,
//! but for a cycle of rings that is *carried*, as [`check_wf2`].
//!
//! An edge `r → s` means PD `r` waits on PD `s`: `r` receives on a channel
//! `s` sends on. A unidirectional channel gives one edge, receiver →
//! sender; `AsyncBi` gives both. A ring its receiver only *takes* from
//! (`ccfg/ready.rs`: every receive on it follows a test that saw a value)
//! gives none, since the receiver never waits on it.
//!
//! A cycle is a circular wait, and the Lean's Wf2 allows none. Yet buffers
//! that go round a cycle of rings, a queue of full ones one way and of free
//! ones back, cannot all be missing at once if they are never dropped out
//! of it. So a cycle is accepted when it is carried:
//!
//! 1. every channel on it is a ring;
//! 2. every PD on it waits on its ring of the cycle at its head, and
//!    *passes on*: once it has received from that ring it sends on the next
//!    ring of the cycle before it is back at its head or at an exit, on
//!    every path of its `notified` graph;
//! 3. some PD on it sends on its ring of the cycle on every path of its
//!    `init` graph, and no PD on it receives from the cycle in `init`.
//!
//! Then the values in the cycle's rings, plus the PDs on it that hold one
//! (between a receive and the send that passes it on), are never none once
//! the `init` send is made: a receive moves a value from a ring to a PD, a
//! send moves it back, and a send that finds its ring full leaves a full
//! ring. A PD waits only at its head (`recv_head.rs`), where it holds
//! nothing. So the rings of the cycle are never all empty while its PDs
//! are all at their heads, and that is what a circular wait round it would
//! be. The book's `checks/carried-cycles.md` has the argument in full. It
//! is an argument on paper: the Lean's Wf2 is plain acyclicity, and its
//! guards read no ring.
//!
//! Parallel channels between one ordered pair are tried in turn: a cycle of
//! PDs is accepted when every choice of channels round it is carried, and
//! is reported once, with the first choice that is not.
//!
//! Each cycle of PDs is found once, by a DFS from its least PD that enters
//! only greater PDs: O(n · (n + E)), ample at embedded scale; Johnson's
//! algorithm if graphs grow.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::ChannelKind;
use crate::base::{ChanId, Idx, PdId};
use crate::ccfg::graph::{Ccfg, Edge, Label, Location};
use crate::ccfg::ready::{promised, received};
use crate::ccfg::System;
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Comm, Event, Tast, TyEnv};

/// The channels on which each PD waits on each other PD: `adj[r][s]`, in
/// channel order.
type Waits = Vec<BTreeMap<usize, Vec<ChanId>>>;

/// Check WF2: the channel dependency graph has no cycle but a carried
/// cycle of rings.
///
/// # Errors
///
/// One diagnostic per cycle of PDs, naming its PDs and channels, at its
/// first channel; for a cycle of rings, why it is not carried.
///
/// # Examples
///
/// ```
/// use fic::ast::RawAst;
/// use fic::foreign::ForeignModules;
/// use fic::parser::parse_system;
/// use fic::wfcheck::check_wf2;
///
/// // The system's declarations alone: with no program to read, every
/// // channel is one its receiver waits on, and no cycle is carried.
/// let wf2 = |src: &str| {
///     let system = parse_system(src).unwrap();
///     let rawast = RawAst { system, programs: Vec::new() };
///     let (env, tenv) = fic::frontend::data_layer(&rawast).unwrap();
///     let (rast, _) = fic::rast::build(&rawast, env, &mut ForeignModules::new()).unwrap();
///     let (tast, _) = fic::tast::build(rast, tenv).unwrap();
///     let graphs = fic::ccfg::build(&tast).unwrap();
///     check_wf2(&tast, &graphs)
/// };
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A --> B;").is_ok());
/// assert!(wf2("ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A <-> B;").is_err());
/// ```
pub fn check_wf2(tast: &Tast, system: &System) -> Result<(), Diagnostics> {
    let tenv = &tast.tenv;
    let mut adj: Waits = vec![BTreeMap::new(); tenv.pds.len()];
    for (id, ch) in tenv.chans.iter_enumerated() {
        let (s, r) = (ch.sender.pd.index(), ch.receiver.pd.index());
        if waited(tenv, system, id) {
            adj[r].entry(s).or_default().push(id);
        }
        if ch.kind == ChannelKind::AsyncBi {
            adj[s].entry(r).or_default().push(id);
        }
    }

    let mut cycles = Vec::new();
    for start in 0..adj.len() {
        cycles_from(&adj, &mut vec![start], &mut cycles);
    }

    let pd = |i: usize| tenv.pds[Idx::new(i)].name.as_str();
    let errors = cycles
        .iter()
        .filter_map(|pds| {
            let (chans, why) = uncarried(tenv, system, &adj, pds)?;
            let path: Vec<&str> = pds.iter().map(|&i| pd(i)).collect();
            let names: Vec<&str> = chans.iter().map(|&c| tenv.chans[c].name.as_str()).collect();
            let why = why.map_or_else(String::new, |w| {
                format!(" — a cycle of rings is accepted when it is carried, and this one is not: {w}")
            });
            // TODO: highlight every channel once `Diagnostic` has secondary spans.
            Some(Diagnostic::at(
                format!(
                    "WF2 violation: channel dependency graph contains a cycle: {} → {} (via channel{}: {}){why}",
                    path.join(" → "),
                    pd(pds[0]),
                    if chans.len() == 1 { "" } else { "s" },
                    names.join(", "),
                ),
                tenv.chans[chans[0]].span.clone(),
                tenv.file.clone(),
            ))
        })
        .collect();
    Diagnostics::finish(errors, ())
}

/// Whether `c`'s receiver waits on it: always, unless `c` is a ring the
/// receiver's program receives on only by takes and tests in no join at
/// its head.
fn waited(tenv: &TyEnv, system: &System, c: ChanId) -> bool {
    let ch = &tenv.chans[c];
    let Some(program) = system.programs.get(ch.receiver.pd) else {
        return true;
    };
    let mut receives = [&program.init, &program.notified]
        .into_iter()
        .chain(&program.protected)
        .flat_map(|g| &g.edges)
        .filter(|e| received(e) == Some(c))
        .peekable();
    ch.buffer.is_none()
        || receives.peek().is_none()
        || receives.any(|e| !e.take)
        || waits_on(&program.notified, c)
}

/// Extend `path` from its last PD, recording it whenever an edge leads back
/// to `path[0]`, and entering only PDs greater than that.
fn cycles_from(adj: &Waits, path: &mut Vec<usize>, cycles: &mut Vec<Vec<usize>>) {
    let (start, current) = (path[0], path[path.len() - 1]);
    for &next in adj[current].keys() {
        if next == start {
            cycles.push(path.clone());
        } else if next > start && !path.contains(&next) {
            path.push(next);
            cycles_from(adj, path, cycles);
            path.pop();
        }
    }
}

/// The first choice of channels round the cycle `pds` that is not carried,
/// one channel per edge `pds[i] → pds[i + 1]`, and why when they are all
/// rings; `None` if every choice is carried.
fn uncarried(
    tenv: &TyEnv,
    system: &System,
    adj: &Waits,
    pds: &[usize],
) -> Option<(Vec<ChanId>, Option<String>)> {
    let n = pds.len();
    let hops: Vec<&[ChanId]> = (0..n)
        .map(|i| adj[pds[i]][&pds[(i + 1) % n]].as_slice())
        .collect();
    let mut pick = vec![0; n];
    loop {
        let chans: Vec<ChanId> = (0..n).map(|i| hops[i][pick[i]]).collect();
        if let Err(why) = carried(tenv, system, pds, &chans) {
            return Some((chans, why));
        }
        // The next choice, the last edge's channel turning fastest.
        let mut i = n;
        loop {
            if i == 0 {
                return None;
            }
            i -= 1;
            pick[i] += 1;
            if pick[i] < hops[i].len() {
                break;
            }
            pick[i] = 0;
        }
    }
}

/// Whether the cycle `pds`, `pds[i]` receiving on `chans[i]` from
/// `pds[i + 1]`, is carried; else why not, or `None` when it is not one of
/// rings.
fn carried(
    tenv: &TyEnv,
    system: &System,
    pds: &[usize],
    chans: &[ChanId],
) -> Result<(), Option<String>> {
    let n = pds.len();
    if chans
        .iter()
        .any(|&c| tenv.chans[c].buffer.is_none() || tenv.chans[c].kind != ChannelKind::AsyncUni)
    {
        return Err(None);
    }
    let chan = |c: ChanId| tenv.chans[c].name.as_str();
    let mut starts = false;
    for i in 0..n {
        let pd = PdId::new(pds[i]);
        // `pds[i]` receives on `from` and sends on `to`, which the PD
        // before it on the path receives on.
        let (from, to) = (chans[i], chans[(i + n - 1) % n]);
        let Some(program) = system.programs.get(pd) else {
            return Err(None);
        };
        let name = &tenv.pds[pd].name;
        if program.init.edges.iter().any(|e| received(e) == Some(from)) {
            return Err(Some(format!(
                "`{name}` receives on `{}` in its `init`",
                chan(from)
            )));
        }
        if !waits_on(&program.notified, from) {
            return Err(Some(format!(
                "`{name}` does not wait on `{}` at its head",
                chan(from)
            )));
        }
        if !passes_on(&program.notified, from, to) {
            return Err(Some(format!(
                "`{name}` does not pass on: after `{}?` it can be back at its head without `{}!`",
                chan(from),
                chan(to)
            )));
        }
        starts |= always_sends(&program.init, to);
    }
    if starts {
        Ok(())
    } else {
        Err(Some(
            "nothing starts it: no PD on it sends on its ring of the cycle on every path of its `init`"
                .to_owned(),
        ))
    }
}

/// Whether `ccfg`, a `notified` graph, waits on ring `on` at its head: a
/// head edge receives on it, or tests it in a join.
fn waits_on(ccfg: &Ccfg, on: ChanId) -> bool {
    ccfg.out_edges(ccfg.init).filter(|e| e.blocks()).any(|e| {
        received(e) == Some(on) || e.guard.as_ref().is_some_and(|g| promised(g).contains(&on))
    })
}

/// The channel `edge` sends on, if it sends on one.
fn sent(edge: &Edge) -> Option<ChanId> {
    match &edge.label {
        Some(Label::Event(Event::Comm(Comm::Send { chan, .. }))) => Some(*chan),
        _ => None,
    }
}

/// The locations of `ccfg` reached from `from` without a send on `to`.
fn before_send(ccfg: &Ccfg, from: Vec<Location>, to: ChanId) -> BTreeSet<Location> {
    let mut reached = BTreeSet::new();
    let mut todo = from;
    while let Some(l) = todo.pop() {
        if reached.insert(l) {
            todo.extend(
                ccfg.out_edges(l)
                    .filter(|e| sent(e) != Some(to))
                    .map(|e| e.target),
            );
        }
    }
    reached
}

/// Whether every path of `ccfg`, a `notified` graph, sends on `to` after a
/// receive on `from` before it is back at the head or at an exit: where the
/// PD holds a value of the cycle, it is at neither.
fn passes_on(ccfg: &Ccfg, from: ChanId, to: ChanId) -> bool {
    let after: Vec<Location> = ccfg
        .edges
        .iter()
        .filter(|e| received(e) == Some(from))
        .map(|e| e.target)
        .collect();
    let holding = before_send(ccfg, after, to);
    !holding.contains(&ccfg.init) && holding.is_disjoint(&ccfg.exits)
}

/// Whether every path of `ccfg`, an `init` graph, sends on `to` before its
/// exit.
fn always_sends(ccfg: &Ccfg, to: ChanId) -> bool {
    before_send(ccfg, vec![ccfg.init], to).is_disjoint(&ccfg.exits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ccfg::build;
    use crate::tast::env::built;

    fn wf2(src: &str) -> Result<(), Diagnostics> {
        programs(src, &[])
    }

    /// WF2 on the system `fis` with the programs `fi`, by PD.
    fn programs(fis: &str, fi: &[(&str, &str)]) -> Result<(), Diagnostics> {
        let (tast, _) = built(fis, fi).expect("builds");
        let system = build(&tast).expect("builds the graphs");
        check_wf2(&tast, &system)
    }

    #[test]
    fn wf2_accepts_acyclic_graphs() {
        for src in [
            "ProtectionDomain A(10);",
            "ProtectionDomain A(10); ProtectionDomain B(20);",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C;",
            // D is isolated.
            "ProtectionDomain A(10); ProtectionDomain B(20);
             ProtectionDomain C(30); ProtectionDomain D(40);
             Chan ab = A --> B; Chan bc = B --> C;",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan ac = A --> C;",
            "ProtectionDomain A(10); ProtectionDomain B(20); Sync Chan ab = A --> B;",
            // Parallel channels close no cycle.
            "ProtectionDomain A(10); ProtectionDomain B(20);
             Chan c1 = A --> B; Chan c2 = A --> B;",
        ] {
            assert!(wf2(src).is_ok(), "{src}");
        }
    }

    #[test]
    fn wf2_rejects_cycles() {
        for src in [
            "ProtectionDomain A(10); ProtectionDomain B(20); Chan ab = A <-> B;",
            "ProtectionDomain A(10); ProtectionDomain B(20);
             Chan ab = A --> B; Chan ba = B --> A;",
            "ProtectionDomain A(10); ProtectionDomain B(20); ProtectionDomain C(30);
             Chan ab = A --> B; Chan bc = B --> C; Chan ca = C --> A;",
            // Mixed kinds; A outranks B so `resolve` accepts the sync channel.
            "ProtectionDomain A(30); ProtectionDomain B(20);
             Chan async_ab = A --> B; Sync Chan sync_ba = B --> A;",
        ] {
            assert!(wf2(src).is_err(), "{src}");
        }
    }

    #[test]
    fn error_message_names_pds_and_channel() {
        let err = wf2("ProtectionDomain A(10); ProtectionDomain B(20);
             Chan my_chan = A <-> B;")
        .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains('A'), "expected PD 'A' in message: {msg}");
        assert!(msg.contains('B'), "expected PD 'B' in message: {msg}");
        assert!(
            msg.contains("my_chan"),
            "expected channel name in message: {msg}"
        );
        assert!(!msg.contains("carried"), "not a cycle of rings: {msg}");
    }

    /// `virt` fills buffers and `copy` empties them: a full queue one way,
    /// a free queue back.
    const POOL: &str = "
        MemoryRegion q_full(0x1000);
        MemoryRegion q_free(0x1000);
        ProtectionDomain virt(99);
        ProtectionDomain copy(98);
        Chan full = virt --> copy via q_full<uint8, 2>;
        Chan free = copy --> virt via q_free<uint8, 2>;
        System = virt ||| copy;
    ";

    const VIRT: &str = "
        @bind(microkit.init)
        proc Init() { full!0 -> full!1 -> Skip; }
        @bind(microkit.notified)
        proc Notified() { free?b -> full!b -> Notified(); }
    ";

    const COPY: &str = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { full?b -> free!b -> Notified(); }
    ";

    /// Why WF2 finds the pool's cycle with these programs not carried.
    fn why(virt: &str, copy: &str) -> String {
        let err = programs(POOL, &[("virt", virt), ("copy", copy)]).unwrap_err();
        assert_eq!(err.0.len(), 1, "{err}");
        err.0[0].message().to_owned()
    }

    #[test]
    fn a_carried_cycle_of_rings_is_accepted() {
        programs(POOL, &[("virt", VIRT), ("copy", COPY)]).expect("carried");
    }

    #[test]
    fn a_pd_that_keeps_a_buffer_does_not_carry() {
        // On one branch `virt` keeps the buffer that came back.
        let keeps = VIRT.replace(
            "free?b -> full!b -> Notified();",
            "free?b -> Refill(b); }
             n: uint8;
             evt retire.|b: uint8|: n = n + 1;
             proc Refill(b: uint8) {
                 [n < 4] full!b -> Notified() [] [n >= 4] retire.b -> Notified();",
        );
        let msg = why(&keeps, COPY);
        assert!(
            msg.contains(
                "`virt` does not pass on: after `free?` it can be back at its head without `full!`"
            ),
            "{msg}"
        );
        assert!(msg.contains("virt → copy → virt"), "{msg}");
        // An exit is the head of the next invocation.
        let skips = COPY.replace("free!b -> Notified();", "Skip;");
        assert!(why(VIRT, &skips).contains("`copy` does not pass on"));
    }

    #[test]
    fn a_cycle_nothing_starts_is_not_carried() {
        let empty = VIRT.replace("full!0 -> full!1 -> Skip;", "Skip;");
        assert!(why(&empty, COPY).contains("nothing starts it"));
        // A send on one branch of `init` only is not on every path.
        let maybe = format!(
            "n: uint8;\n{}",
            VIRT.replace(
                "full!0 -> full!1 -> Skip;",
                "[n < 2] full!n -> Skip [] [n >= 2] Skip;"
            )
        );
        assert!(why(&maybe, COPY).contains("nothing starts it"));
    }

    /// A ring that is only looked at and taken from is no wait: `copy`
    /// never sleeps on `spare`, so `spare` and `used` close no cycle.
    #[test]
    fn a_ring_only_taken_from_is_no_edge() {
        let fis = "
            MemoryRegion q_full(0x1000);
            MemoryRegion q_spare(0x1000);
            MemoryRegion q_used(0x1000);
            ProtectionDomain virt(99);
            ProtectionDomain copy(98);
            ProtectionDomain client(97);
            Chan full = virt --> copy via q_full<uint8, 2>;
            Chan spare = client --> copy via q_spare<uint8, 1>;
            Chan used = copy --> client via q_used<uint8, 1>;
            System = virt ||| copy ||| client;
        ";
        let virt = "
            @bind(microkit.init)
            proc Init() { full!0 -> Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }
        ";
        let client = "
            @bind(microkit.init)
            proc Init() { spare!0 -> Skip; }
            @bind(microkit.notified)
            proc Notified() { used?b -> Notified(); }
        ";
        let takes = "
            evt drop: {}
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { full?f -> Have(); }
            proc Have() {
                    [spare.ready] spare?c -> used!c -> Notified()
                 [] [!spare.ready] drop -> Notified();
            }
        ";
        let all = |copy| [("virt", virt), ("copy", copy), ("client", client)];
        programs(fis, &all(takes)).expect("no cycle");
        // Waiting on `spare` at the head closes the cycle; `client` keeps
        // what it is sent, so it is not carried.
        let waits = "
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { [full.ready && spare.ready] full?f -> spare?c -> used!c -> Notified(); }
        ";
        let err = programs(fis, &all(waits)).unwrap_err();
        assert!(
            err.0[0].message().contains("`client` does not pass on"),
            "{err}"
        );
    }

    /// Two rings one way give two cycles of channels: each is checked, and
    /// the cycle of PDs is reported once, with the first that fails.
    #[test]
    fn every_choice_of_parallel_rings_is_checked() {
        let fis = POOL.replace(
            "System = virt ||| copy;",
            "MemoryRegion q_more(0x1000);
             Chan more = virt --> copy via q_more<uint8, 2>;
             System = virt ||| copy;",
        );
        let copy = COPY.replace(
            "full?b -> free!b -> Notified();",
            "full?b -> free!b -> Notified() [] more?c -> free!c -> Notified();",
        );
        // `virt` passes `free` on to `full` and never to `more`.
        let err = programs(&fis, &[("virt", VIRT), ("copy", &copy)]).unwrap_err();
        assert_eq!(err.0.len(), 1, "{err}");
        let msg = err.0[0].message();
        assert!(msg.contains("via channels: free, more"), "{msg}");
        assert!(
            msg.contains("after `free?` it can be back at its head without `more!`"),
            "{msg}"
        );
        // Passing it on to either carries both cycles.
        let virt = "
            n: uint8;
            evt turn: n = 1 - n;
            @bind(microkit.init)
            proc Init() { full!0 -> more!1 -> Skip; }
            @bind(microkit.notified)
            proc Notified() { free?b -> turn -> Out(b); }
            proc Out(b: uint8) { [n == 0] full!b -> Notified() [] [n != 0] more!b -> Notified(); }
        ";
        let err = programs(&fis, &[("virt", virt), ("copy", &copy)]).unwrap_err();
        assert!(
            err.0[0].message().contains("`virt` does not pass on"),
            "{err}"
        );
    }

    /// A PD that never receives on its ring of the cycle never passes it
    /// on, though no path of its says so.
    #[test]
    fn a_pd_that_does_not_wait_on_the_cycle_does_not_carry() {
        let deaf = VIRT.replace("free?b -> full!b -> Notified();", "Skip;");
        assert!(why(&deaf, COPY).contains("`virt` does not wait on `free` at its head"));
    }

    #[test]
    fn a_receive_from_the_cycle_in_init_is_not_carried() {
        let early = COPY.replace("proc Init() { Skip; }", "proc Init() { full?b -> Skip; }");
        assert!(why(VIRT, &early).contains("`copy` receives on `full` in its `init`"));
    }
}
