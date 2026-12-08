//! Belts and conveyors: the conditions on a group of buffered channels
//! round which a fixed set of buffers goes, as [`check_conveyors`].
//!
//! A belt is a set of queues; queue `a` is *followed by* `b` of the same
//! belt when `a`'s receiver is `b`'s sender. A conveyor is a set of belts; a
//! *bridge* leads from a last queue of one belt to a first queue of another
//! at the protection domain where the one ends and the other starts. `a`
//! *feeds* `b` when `b` follows it or a bridge leads to it.
//!
//! On a belt: no cycle, one piece, a bar exactly between the queues that
//! share a sender or a receiver, one payload type. On a conveyor: every
//! step can be undone by going round (`a` feeds `b` only if `b` reaches
//! `a`), one piece, one payload type, no queue in two belts and no belt in
//! two conveyors, and no synchronous channel at any of its protection
//! domains. The first two together are strong connectivity of *feeds*,
//! which is how they are checked; an open end is reported by name, being
//! the commonest way to break them.
//!
//! The sizes of the queues and what a program does with a buffer are not
//! checked here.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::{BeltDecl, ChannelKind, ConveyorDecl, Member, System};
use crate::base::{ChanId, Idx, PdId};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::{Conveyors, TyEnv};

/// A belt with its queues resolved.
struct Belt<'a> {
    decl: &'a BeltDecl,
    /// The queues, each with where it was written and its bar group.
    queues: Vec<(ChanId, &'a Member, usize)>,
}

/// Check every belt and conveyor of `system`, whose channels `tenv` types.
///
/// # Errors
///
/// One diagnostic per broken condition, at the name it concerns.
///
/// # Examples
///
/// ```
/// use fic::ast::RawAst;
/// use fic::foreign::ForeignModules;
/// use fic::parser::parse_system;
/// use fic::wfcheck::check_conveyors;
///
/// let conveyors = |src: &str| {
///     let system = parse_system(src).unwrap();
///     let programs = system.protection_domains.iter()
///         .map(|_| fic::parser::parse_program("").unwrap())
///         .collect();
///     let rawast = RawAst { system, programs };
///     let (env, tenv) = fic::frontend::data_layer(&rawast).unwrap();
///     let (rast, _) = fic::rast::build(&rawast, env, &mut ForeignModules::new()).unwrap();
///     let (tast, _) = fic::tast::build(rast, tenv).unwrap();
///     check_conveyors(&rawast.system, &tast.tenv)
/// };
/// let ring = "ProtectionDomain A(10); ProtectionDomain B(20);
///     MemoryRegion r1(0x1000); MemoryRegion r2(0x1000);
///     Chan out = A --> B via r1<uint64>; Chan back = B --> A via r2<uint64>;
///     Belt there = { out }; Belt home = { back };";
/// assert!(conveyors(&format!("{ring} Conveyor c = {{ there, home }};")).is_ok());
/// // `there` ends at B, where no belt of the conveyor starts.
/// assert!(conveyors(&format!("{ring} Conveyor c = {{ there }};")).is_err());
/// ```
pub fn check_conveyors(system: &System, tenv: &TyEnv) -> Result<Conveyors, Diagnostics> {
    let mut errors = Vec::new();
    let mut err = |message: String, at: &Member| {
        errors.push(Diagnostic::at(message, at.span.clone(), tenv.file.clone()));
    };
    let chan_named: BTreeMap<&str, ChanId> = tenv
        .chans
        .iter_enumerated()
        .map(|(id, ch)| (ch.name.as_str(), id))
        .collect();

    // The belts: their queues resolved, each queue in one belt.
    let mut belts: Vec<Belt<'_>> = Vec::new();
    let mut belt_of: BTreeMap<usize, &str> = BTreeMap::new();
    for decl in &system.belts {
        let name = Member {
            name: decl.name.clone(),
            span: decl.name_span.clone(),
        };
        if belts.iter().any(|b| b.decl.name == decl.name) {
            err(format!("belt `{}` is declared twice", decl.name), &name);
            continue;
        }
        let queues = queues_of(decl, &chan_named, &mut belt_of, tenv, &mut err);
        let belt = Belt { decl, queues };
        check_belt(&belt, tenv, &mut err);
        belts.push(belt);
    }

    // The conveyors: their belts resolved, each belt in one conveyor.
    let mut names = Vec::new();
    let mut queue_of = Vec::new();
    let mut conveyor_of: BTreeMap<&str, &str> = BTreeMap::new();
    for decl in &system.conveyors {
        let name = Member {
            name: decl.name.clone(),
            span: decl.name_span.clone(),
        };
        if names.contains(&decl.name) {
            err(format!("conveyor `{}` is declared twice", decl.name), &name);
            continue;
        }
        let mut members = Vec::new();
        for member in &decl.belts {
            let Some(belt) = belts.iter().find(|b| b.decl.name == member.name) else {
                err(
                    format!("conveyor `{}`: `{}` is not a belt", decl.name, member.name),
                    member,
                );
                continue;
            };
            if let Some(other) = conveyor_of.insert(&belt.decl.name, &decl.name) {
                err(
                    format!(
                        "belt `{}` is already in conveyor `{other}`; a belt is in at most one conveyor",
                        member.name
                    ),
                    member,
                );
            } else {
                members.push(belt);
            }
        }
        check_conveyor(decl, &name, &members, tenv, &mut err);
        let index = names.len();
        names.push(decl.name.clone());
        queue_of.extend(
            members
                .iter()
                .flat_map(|b| b.queues.iter().map(move |&(id, ..)| (id, index))),
        );
    }
    for belt in &belts {
        if !conveyor_of.contains_key(belt.decl.name.as_str()) {
            let name = Member {
                name: belt.decl.name.clone(),
                span: belt.decl.name_span.clone(),
            };
            err(
                format!(
                    "belt `{}` is in no conveyor; a belt alone gives its buffers no way back",
                    belt.decl.name
                ),
                &name,
            );
        }
    }

    Diagnostics::finish(errors, Conveyors::new(names, queue_of))
}

/// The queues of the belt `decl`, resolved: each a buffered channel in no
/// other belt, which `belt_of` records.
fn queues_of<'a>(
    decl: &'a BeltDecl,
    chan_named: &BTreeMap<&str, ChanId>,
    belt_of: &mut BTreeMap<usize, &'a str>,
    tenv: &TyEnv,
    err: &mut impl FnMut(String, &Member),
) -> Vec<(ChanId, &'a Member, usize)> {
    let mut queues = Vec::new();
    for (group, members) in decl.groups.iter().enumerate() {
        for member in members {
            let Some(&id) = chan_named.get(member.name.as_str()) else {
                err(
                    format!("belt `{}`: `{}` is not a channel", decl.name, member.name),
                    member,
                );
                continue;
            };
            let ch = &tenv.chans[id];
            if ch.kind != ChannelKind::AsyncUni || ch.payload.is_none() {
                err(
                    format!(
                        "belt `{}`: `{}` is not a buffered channel; a queue of a belt carries a value, `via region<T>`",
                        decl.name, member.name
                    ),
                    member,
                );
            } else if let Some(other) = belt_of.insert(id.index(), &decl.name) {
                err(
                    format!(
                        "`{}` is already a queue of belt `{other}`; a channel is in at most one belt",
                        member.name
                    ),
                    member,
                );
            } else {
                queues.push((id, member, group));
            }
        }
    }
    queues
}

/// The conditions on one belt.
fn check_belt(belt: &Belt<'_>, tenv: &TyEnv, err: &mut impl FnMut(String, &Member)) {
    let name = &belt.decl.name;
    let (snd, rcv) = (
        |c: ChanId| tenv.chans[c].sender.pd,
        |c: ChanId| tenv.chans[c].receiver.pd,
    );
    let pd = |p: PdId| tenv.pds[p].name.as_str();

    // One payload type.
    if let Some(&(first, first_at, _)) = belt.queues.first() {
        for &(id, at, _) in &belt.queues[1..] {
            if tenv.chans[id].payload != tenv.chans[first].payload {
                err(
                    format!(
                        "belt `{name}`: `{}` does not carry what `{}` carries; the queues of a belt have one payload type",
                        at.name, first_at.name
                    ),
                    at,
                );
            }
        }
    }

    // A bar exactly between the queues that share a sender or a receiver.
    for (i, &(a, a_at, a_group)) in belt.queues.iter().enumerate() {
        for &(b, b_at, b_group) in &belt.queues[i + 1..] {
            let shared = if snd(a) == snd(b) {
                Some(("leave", snd(a)))
            } else if rcv(a) == rcv(b) {
                Some(("arrive at", rcv(a)))
            } else {
                None
            };
            match (shared, a_group == b_group) {
                (Some((verb, p)), false) => err(
                    format!(
                        "belt `{name}`: `{}` and `{}` both {verb} `{}`, so they are the branches of a fork or of a merge: join them with a bar, `{} | {}`",
                        a_at.name, b_at.name, pd(p), a_at.name, b_at.name
                    ),
                    b_at,
                ),
                (None, true) => err(
                    format!(
                        "belt `{name}`: `{} | {}` joins two queues that neither leave one protection domain nor arrive at one; a bar joins the branches of a fork or of a merge",
                        a_at.name, b_at.name
                    ),
                    b_at,
                ),
                _ => {}
            }
        }
    }

    // No cycle, and one piece.
    let ids: Vec<ChanId> = belt.queues.iter().map(|&(id, ..)| id).collect();
    let follows = edges(&ids, |a, b| rcv(a) == snd(b));
    let reach = reachability(&follows);
    if let Some(i) = (0..ids.len()).find(|&i| reach[i][i]) {
        let at = belt.queues[i].1;
        err(
            format!(
                "belt `{name}` goes round: following `{}` leads back to it; a belt has a start and an end, and it is a conveyor that goes round",
                at.name
            ),
            at,
        );
    }
    if let Some(i) = stray(&follows) {
        let at = belt.queues[i].1;
        err(
            format!(
                "belt `{name}` is in two pieces: `{}` neither follows nor is followed by a queue of the piece `{}` is in",
                at.name, belt.queues[0].1.name
            ),
            at,
        );
    }
}

/// The conditions on one conveyor, of the belts `members`.
fn check_conveyor(
    decl: &ConveyorDecl,
    name_at: &Member,
    members: &[&Belt<'_>],
    tenv: &TyEnv,
    err: &mut impl FnMut(String, &Member),
) {
    let name = &decl.name;
    let (snd, rcv) = (
        |c: ChanId| tenv.chans[c].sender.pd,
        |c: ChanId| tenv.chans[c].receiver.pd,
    );
    let pd = |p: PdId| tenv.pds[p].name.as_str();

    // The queues, each with its belt's index.
    let queues: Vec<(ChanId, &Member, usize)> = members
        .iter()
        .enumerate()
        .flat_map(|(b, belt)| belt.queues.iter().map(move |&(id, at, _)| (id, at, b)))
        .collect();
    let Some(&(first, first_at, _)) = queues.first() else {
        return;
    };

    // One payload type.
    if let Some(&(_, at, _)) = queues
        .iter()
        .find(|&&(id, ..)| tenv.chans[id].payload != tenv.chans[first].payload)
    {
        err(
            format!(
                "conveyor `{name}`: `{}` does not carry what `{}` carries; the queues of a conveyor have one payload type",
                at.name, first_at.name
            ),
            at,
        );
    }

    // Followed by, within a belt; first and last queues; bridges between belts.
    let ids: Vec<ChanId> = queues.iter().map(|&(id, ..)| id).collect();
    let n = ids.len();
    let same_belt = |i: usize, j: usize| queues[i].2 == queues[j].2;
    let follows: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            (0..n)
                .filter(|&j| i != j && same_belt(i, j) && rcv(ids[i]) == snd(ids[j]))
                .collect()
        })
        .collect();
    let last: Vec<bool> = follows.iter().map(Vec::is_empty).collect();
    let first_q: Vec<bool> = (0..n)
        .map(|j| !follows.iter().any(|out| out.contains(&j)))
        .collect();
    let mut feeds = follows.clone();
    for i in (0..n).filter(|&i| last[i]) {
        for j in (0..n).filter(|&j| first_q[j] && !same_belt(i, j)) {
            if rcv(ids[i]) == snd(ids[j]) {
                feeds[i].push(j);
            }
        }
    }

    // An open end, or an open start: the commonest ways to have no way back.
    let mut open = false;
    for i in 0..n {
        let (at, belt) = (queues[i].1, &members[queues[i].2].decl.name);
        let fed = feeds.iter().any(|out| out.contains(&i));
        let (ends, starts) = (last[i] && feeds[i].is_empty(), first_q[i] && !fed);
        open |= ends || starts;
        if ends {
            err(
                format!(
                    "conveyor `{name}`: belt `{belt}` ends at `{}`, after `{}`, where no belt of `{name}` starts; a buffer that arrives there cannot go on",
                    pd(rcv(ids[i])), at.name
                ),
                at,
            );
        }
        if starts {
            err(
                format!(
                    "conveyor `{name}`: belt `{belt}` starts at `{}`, before `{}`, where no belt of `{name}` ends; no buffer ever arrives there",
                    pd(snd(ids[i])), at.name
                ),
                at,
            );
        }
    }

    // Every step can be undone by going round, and the conveyor is in one piece.
    if !open {
        let reach = reachability(&feeds);
        let one_way = (0..n)
            .flat_map(|i| feeds[i].iter().map(move |&j| (i, j)))
            .find(|&(i, j)| !reach[j][i]);
        if let Some((i, j)) = one_way {
            err(
                format!(
                    "conveyor `{name}`: a buffer that goes from `{}` on to `{}` can never come back to `{}`; every step on a conveyor has a way back",
                    queues[i].1.name, queues[j].1.name, queues[i].1.name
                ),
                queues[j].1,
            );
        } else if let Some(i) = stray(&feeds) {
            err(
                format!(
                    "conveyor `{name}` is in two pieces: no belt joins `{}` to `{}`",
                    queues[i].1.name, first_at.name
                ),
                queues[i].1,
            );
        }
    }

    check_async(name, name_at, &ids, tenv, err);
}

/// No synchronous channel at a protection domain of the conveyor `name`,
/// whose queues are `ids`.
fn check_async(
    name: &str,
    name_at: &Member,
    ids: &[ChanId],
    tenv: &TyEnv,
    err: &mut impl FnMut(String, &Member),
) {
    let pd = |p: PdId| tenv.pds[p].name.as_str();
    let on: BTreeSet<usize> = ids
        .iter()
        .flat_map(|&c| {
            let ch = &tenv.chans[c];
            [ch.sender.pd.index(), ch.receiver.pd.index()]
        })
        .collect();
    for ch in tenv.chans.iter() {
        if ch.kind != ChannelKind::SyncUni {
            continue;
        }
        if let Some(p) = [ch.sender.pd, ch.receiver.pd]
            .into_iter()
            .find(|p| on.contains(&p.index()))
        {
            err(
                format!(
                    "conveyor `{name}`: `{}` is on the conveyor and on the synchronous channel `{}`; a protection domain of a conveyor communicates asynchronously only",
                    pd(p), ch.name
                ),
                name_at,
            );
        }
    }
}

/// The graph on `ids` with an edge `i → j` wherever `related(ids[i], ids[j])`.
fn edges(ids: &[ChanId], related: impl Fn(ChanId, ChanId) -> bool) -> Vec<Vec<usize>> {
    (0..ids.len())
        .map(|i| {
            (0..ids.len())
                .filter(|&j| i != j && related(ids[i], ids[j]))
                .collect()
        })
        .collect()
}

/// `reach[i][j]`: whether a path of one edge or more leads from `i` to `j`.
fn reachability(graph: &[Vec<usize>]) -> Vec<Vec<bool>> {
    let n = graph.len();
    let mut reach = vec![vec![false; n]; n];
    for (start, row) in reach.iter_mut().enumerate() {
        let mut todo = graph[start].clone();
        while let Some(i) = todo.pop() {
            if !row[i] {
                row[i] = true;
                todo.extend(&graph[i]);
            }
        }
    }
    reach
}

/// A node that no path joins to node 0, the edges read both ways; `None`
/// when the graph is in one piece.
fn stray(graph: &[Vec<usize>]) -> Option<usize> {
    let n = graph.len();
    let mut both = vec![Vec::new(); n];
    for (i, out) in graph.iter().enumerate() {
        for &j in out {
            both[i].push(j);
            both[j].push(i);
        }
    }
    let mut seen = vec![false; n];
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        if i < n && !seen[i] {
            seen[i] = true;
            todo.extend(&both[i]);
        }
    }
    seen.iter().position(|&s| !s)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::parser::parse_system;
    use crate::tast::env::built;

    /// Protection domains `pds` and buffered channels `chans`, each
    /// `(name, sender, receiver)` and carrying a `uint64`.
    fn system(pds: &[&str], chans: &[(&str, &str, &str)]) -> String {
        let mut src = String::new();
        for (i, pd) in pds.iter().enumerate() {
            writeln!(src, "ProtectionDomain {pd}({});", 10 + i).unwrap();
        }
        for (name, sender, receiver) in chans {
            writeln!(
                src,
                "MemoryRegion r_{name}(0x1000);\nChan {name} = {sender} --> {receiver} via r_{name}<uint64>;"
            )
            .unwrap();
        }
        src
    }

    fn check(src: &str) -> Result<Conveyors, Diagnostics> {
        let system = parse_system(src).expect("parses");
        let (tast, _) = built(src, &[]).expect("builds");
        check_conveyors(&system, &tast.tenv)
    }

    /// The message of the one error `src` has.
    fn error(src: &str) -> String {
        let errors = check(src).expect_err("a condition is broken");
        assert_eq!(errors.0.len(), 1, "{errors}");
        errors.0[0].message().to_owned()
    }

    /// The echo server's receive path: the device, the driver, the receive
    /// virtualiser and a copier per client.
    fn rx() -> String {
        system(
            &["nic", "driver", "net_virt_rx", "copier0", "copier1"],
            &[
                ("rx_used", "nic", "driver"),
                ("rx_drv_active", "driver", "net_virt_rx"),
                ("cpy_rx0_active", "net_virt_rx", "copier0"),
                ("cpy_rx1_active", "net_virt_rx", "copier1"),
                ("cpy_rx0_free", "copier0", "net_virt_rx"),
                ("cpy_rx1_free", "copier1", "net_virt_rx"),
                ("rx_drv_free", "net_virt_rx", "driver"),
                ("rx_avail", "driver", "nic"),
            ],
        )
    }

    const RX_ACTIVE: &str =
        "Belt rx_active = { rx_used, rx_drv_active, cpy_rx0_active | cpy_rx1_active };";
    const RX_FREE: &str = "Belt rx_free = { cpy_rx0_free | cpy_rx1_free, rx_drv_free, rx_avail };";

    /// Two rings that share no protection domain, a belt per queue.
    fn two_rings() -> String {
        system(
            &["p", "q", "r", "s"],
            &[
                ("pq", "p", "q"),
                ("qp", "q", "p"),
                ("rs", "r", "s"),
                ("sr", "s", "r"),
            ],
        ) + "Belt b1 = { pq }; Belt b2 = { qp }; Belt b3 = { rs }; Belt b4 = { sr };"
    }

    #[test]
    fn the_receive_path_is_a_conveyor() {
        let src = rx() + RX_ACTIVE + RX_FREE + "Conveyor rx = { rx_free, rx_active };";
        let conveyors = check(&src).expect("well formed");
        assert_eq!(conveyors.names, ["rx"]);
        let (tast, _) = built(&src, &[]).unwrap();
        assert!(tast
            .tenv
            .chans
            .iter_enumerated()
            .all(|(id, _)| conveyors.of(id) == Some(0)));
    }

    #[test]
    fn the_transmit_path_is_a_conveyor() {
        let src = system(
            &["client0", "client1", "net_virt_tx", "driver", "nic"],
            &[
                ("tx_cli0_active", "client0", "net_virt_tx"),
                ("tx_cli1_active", "client1", "net_virt_tx"),
                ("tx_drv_active", "net_virt_tx", "driver"),
                ("tx_avail", "driver", "nic"),
                ("tx_used", "nic", "driver"),
                ("tx_drv_free", "driver", "net_virt_tx"),
                ("tx_cli0_free", "net_virt_tx", "client0"),
                ("tx_cli1_free", "net_virt_tx", "client1"),
            ],
        )
            + "Belt tx_active = { tx_cli0_active | tx_cli1_active, tx_drv_active, tx_avail };
             Belt tx_free = { tx_used, tx_drv_free, tx_cli0_free | tx_cli1_free };
             Conveyor tx = { tx_active, tx_free };";
        assert!(check(&src).is_ok());
    }

    #[test]
    fn a_system_without_belts_has_no_conveyor() {
        let conveyors = check(&rx()).expect("nothing to check");
        assert!(conveyors.names.is_empty());
    }

    #[test]
    fn an_open_end_is_named() {
        let src = system(
            &["a", "b", "c"],
            &[("ab", "a", "b"), ("bc", "b", "c"), ("ca", "c", "a")],
        ) + "Belt out = { ab }; Belt back = { ca }; Conveyor v = { out, back };";
        let errors = check(&src).expect_err("open at b and at c");
        let text = format!("{errors}");
        assert!(text.contains("belt `out` ends at `b`"), "{text}");
        assert!(text.contains("belt `back` starts at `c`"), "{text}");
    }

    #[test]
    fn a_fork_without_a_bar_is_reported() {
        let active = "Belt rx_active = { rx_used, rx_drv_active, cpy_rx0_active, cpy_rx1_active };";
        let msg = error(&(rx() + active + RX_FREE + "Conveyor rx = { rx_active, rx_free };"));
        assert!(msg.contains("both leave `net_virt_rx`"), "{msg}");
        assert!(msg.contains("cpy_rx0_active | cpy_rx1_active"), "{msg}");
    }

    #[test]
    fn a_bar_that_joins_no_fork_is_reported() {
        let active =
            "Belt rx_active = { rx_used | rx_drv_active, cpy_rx0_active | cpy_rx1_active };";
        let msg = error(&(rx() + active + RX_FREE + "Conveyor rx = { rx_active, rx_free };"));
        assert!(msg.contains("`rx_used | rx_drv_active`"), "{msg}");
    }

    #[test]
    fn a_belt_that_goes_round_is_reported() {
        let src = system(&["a", "b"], &[("ab", "a", "b"), ("ba", "b", "a")])
            + "Belt ring = { ab, ba }; Conveyor v = { ring };";
        let text = format!("{}", check(&src).expect_err("a belt has an end"));
        assert!(text.contains("belt `ring` goes round"), "{text}");
    }

    #[test]
    fn a_belt_in_two_pieces_is_reported() {
        let text = format!(
            "{}",
            check(
                &(two_rings()
                    .replace("Belt b1 = { pq };", "Belt b1 = { pq, rs };")
                    .replace("Belt b3 = { rs };", "")
                    + "Conveyor v = { b1, b2, b4 };")
            )
            .expect_err("pq and rs are not joined")
        );
        assert!(text.contains("belt `b1` is in two pieces"), "{text}");
    }

    #[test]
    fn a_step_with_no_way_back_is_reported() {
        // Two rings, p-q and r-s, and one step from the first to the second:
        // `in1` is followed by `step` in its belt, and nothing leads back.
        let src = system(
            &["p", "q", "r", "s"],
            &[
                ("out1", "p", "q"),
                ("in1", "q", "p"),
                ("home1", "q", "p"),
                ("step", "p", "r"),
                ("out2", "r", "s"),
                ("in2", "s", "r"),
            ],
        ) + "Belt a = { out1 }; Belt b = { home1 }; Belt x = { in1, step };
             Belt d = { out2 }; Belt e = { in2 };
             Conveyor v = { a, b, x, d, e };";
        let msg = error(&src);
        assert!(msg.contains("can never come back"), "{msg}");
    }

    #[test]
    fn two_rings_are_not_one_conveyor() {
        let msg = error(&(two_rings() + "Conveyor v = { b1, b2, b3, b4 };"));
        assert!(msg.contains("is in two pieces"), "{msg}");
    }

    #[test]
    fn two_rings_are_two_conveyors() {
        let conveyors = check(&(two_rings() + "Conveyor v = { b1, b2 }; Conveyor w = { b3, b4 };"))
            .expect("each is a ring");
        assert_eq!(conveyors.names, ["v", "w"]);
    }

    #[test]
    fn a_synchronous_channel_on_a_conveyor_is_reported() {
        let src = "ProtectionDomain a(10); ProtectionDomain b(20); ProtectionDomain timer(30);
             MemoryRegion r1(0x1000); MemoryRegion r2(0x1000);
             Chan ab = a --> b via r1<uint64>; Chan ba = b --> a via r2<uint64>;
             Sync Chan arm = a --> timer;
             Belt out = { ab }; Belt back = { ba }; Conveyor v = { out, back };";
        let msg = error(src);
        assert!(msg.contains("synchronous channel `arm`"), "{msg}");
    }

    #[test]
    fn the_members_are_checked() {
        let ring = system(&["a", "b"], &[("ab", "a", "b"), ("ba", "b", "a")]);
        for (decls, expected) in [
            (
                "Belt out = { nope }; Belt back = { ba };",
                "is not a channel",
            ),
            (
                "Belt out = { ab }; Belt back = { ba }; Belt again = { ab };",
                "at most one belt",
            ),
            (
                "Belt out = { ab }; Belt back = { ba }; Conveyor w = { nope };",
                "is not a belt",
            ),
            (
                "Belt out = { ab }; Belt back = { ba }; Conveyor w = { out };",
                "at most one conveyor",
            ),
            (
                "Belt out = { ab }; Belt back = { ba }; Belt out = { ab };",
                "declared twice",
            ),
        ] {
            let text = match check(&format!("{ring}{decls} Conveyor v = {{ out, back }};")) {
                Err(errors) => format!("{errors}"),
                Ok(_) => panic!("{decls}: accepted"),
            };
            assert!(text.contains(expected), "{decls}: {text}");
        }
    }

    #[test]
    fn a_queue_is_a_buffered_channel() {
        let src = "ProtectionDomain a(10); ProtectionDomain b(20);
             MemoryRegion r1(0x1000);
             Chan ab = a --> b via r1<uint64>; Chan ba = b --> a;
             Belt out = { ab }; Belt back = { ba }; Conveyor v = { out, back };";
        let text = format!("{}", check(src).expect_err("ba carries nothing"));
        assert!(text.contains("`ba` is not a buffered channel"), "{text}");
    }

    #[test]
    fn a_conveyor_has_one_payload_type() {
        let src = "ProtectionDomain a(10); ProtectionDomain b(20);
             MemoryRegion r1(0x1000); MemoryRegion r2(0x1000);
             Chan ab = a --> b via r1<uint64>; Chan ba = b --> a via r2<uint8>;
             Belt out = { ab }; Belt back = { ba }; Conveyor v = { out, back };";
        let msg = error(src);
        assert!(msg.contains("one payload type"), "{msg}");
    }

    #[test]
    fn a_belt_in_no_conveyor_is_reported() {
        let src = system(&["a", "b"], &[("ab", "a", "b")]) + "Belt out = { ab };";
        let msg = error(&src);
        assert!(msg.contains("is in no conveyor"), "{msg}");
    }
}
