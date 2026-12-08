//! A buffered channel in the unit: filib's calls by channel id, declared
//! after the unit's imports; the unit only supplies filib's hooks, among
//! them its rings by channel id, from the middle end's [`Ring`]s.
//! - `c!e` goes through `fi_send`, which notifies only if it was enqueued;
//!   a value with padding is first copied field by field (`copy`).
//! - `c?x` is enabled when `fi_recv` takes a value, whatever notification
//!   woke the PD; `machine.rs` loops, so the PD drains the ring.
//! - `c.ready` is `fi_ready`: the ring holds a value, which stays until the
//!   receiver takes it. In the guard of a receive the PD waits on it is
//!   `fi_ready_or_ask`, which on an empty ring has asked to be notified, as
//!   an empty `fi_recv` has, so a PD parked on the false guard wakes on a
//!   send; anywhere else nothing waits on the answer, and it only looks.
//!
//! A channel declared `by "ring.pnk"` goes through that file's four
//! functions instead (`foreign::pnk::ring`), each given the ring's address
//! in this PD and its capacity. The unit joins them as filib's `chan.rs`
//! joins its ring's ([`PANCAKE`]): a send notifies when the function says it
//! claimed a request, and a receive asks and then takes, so a take always
//! follows a look that saw a value, which is what its contract requires and
//! what nothing but this C provides. Such a channel has no entry in filib's
//! table.

use std::fmt::Write as _;

use crate::base::{ChanId, Endpoint};
use crate::ccfg::ring::bytes;
use crate::ccfg::Ring;
use crate::foreign::c::header::c_decl;
use crate::foreign::pnk::ring::{ASK, READY};
use crate::tast::Ty;

use super::copy;
use super::machine::Reads;
use super::names::CView;

/// What filib needs from a unit and the calls it makes: the image build
/// hides them from foreign code.
pub(crate) const HIDDEN: [&str; 6] = [
    "fi_send",
    "fi_recv",
    "fi_ready",
    "fi_ready_or_ask",
    "fic_notify",
    "fic_rings",
];

/// The channel calls, by Microkit channel id.
const CALLS: &str = "\
bool fi_send(microkit_channel ch, const void *src, size_t len);
bool fi_recv(microkit_channel ch, void *dst, size_t len);
bool fi_ready(microkit_channel ch);
bool fi_ready_or_ask(microkit_channel ch);
";

/// Microkit's hooks for filib, in every unit (filib is linked whole): the
/// notify (`microkit_notify` is inline), and `fic_rings`, the rings by
/// channel id, laid out as filib's `Ring` (`#[repr(C)]`).
const HOOKS: &str = "\
/* filib's hooks: the notify, and each channel's ring (zero if none). */
struct fi_ring { void *base_address; uint32_t capacity; size_t slot_size; };
void fic_notify(microkit_channel ch) { microkit_notify(ch); }
";

/// The Pancake ring functions, which `cake` compiles with word arguments
/// and a word result, and the unit's two joins of them. A value crosses as
/// a word: a scalar's bytes are its low ones (`AArch64` is little-endian).
const PANCAKE: &str = "\
/* The rings a Pancake file works: its four functions, a ring's address
 * and capacity first. */
uint64_t fic_ring_send(uint64_t q, uint64_t cap, uint64_t v);
uint64_t fic_ring_ready(uint64_t q, uint64_t cap);
uint64_t fic_ring_ask(uint64_t q, uint64_t cap);
uint64_t fic_ring_take(uint64_t q, uint64_t cap);

/* `c!v`: 0 lost; 2 says the receiver's request was claimed, so notify. */
static inline bool fic_pnk_send(microkit_channel ch, uint64_t q, uint64_t cap, uint64_t v) {
    uint64_t sent = fic_ring_send(q, cap, v);
    if (sent == 2) {
        microkit_notify(ch);
    }
    return sent != 0;
}

/* `c?x`: look, leaving a request on an empty ring; take only a value seen. */
static inline bool fic_pnk_recv(uint64_t q, uint64_t cap, void *dst, size_t len) {
    if (!fic_ring_ask(q, cap)) {
        return false;
    }
    uint64_t v = fic_ring_take(q, cap);
    if (len != 0) {
        __builtin_memcpy(dst, &v, len);
    }
    return true;
}

";

/// `chan`'s ring as a Pancake function takes it, if a Pancake file works
/// it: its address in this PD and its capacity.
fn pancake(names: CView<'_>, chan: ChanId) -> Option<String> {
    let buffer = names.view.chan(chan).buffer.as_ref()?;
    buffer.by.as_ref()?;
    let (end, _) = names.view.chan(chan).end(names.view.pd)?;
    let ring = of(names, chan)?;
    let m = &names.view.tenv.mappings[buffer.mapping(end)];
    Some(format!("{:#x}ull, {}ull", m.vaddr, ring.capacity))
}

/// Whether a Pancake file works one of this program's rings: the unit then
/// links that file's object and sets up its runtime.
pub(crate) fn has_pancake(names: CView<'_>) -> bool {
    names
        .ends()
        .any(|(chan, _, _)| pancake(names, chan).is_some())
}

/// `chan`'s ring, if it is buffered: the one test for whether a channel's
/// events go through filib, so a call always has its `fic_rings` entry.
pub(super) fn of(names: CView<'_>, chan: ChanId) -> Option<&Ring> {
    names.rings[chan].as_ref()
}

/// The buffered channels this program receives on, as C ids.
pub(super) fn receives(names: CView<'_>) -> Vec<String> {
    names
        .ends()
        .filter(|(chan, end, _)| *end == Endpoint::Receiver && of(names, *chan).is_some())
        .map(|(chan, _, _)| names.c_chan(chan).into_owned())
        .collect()
}

/// The channel calls if the program has a buffered end, and filib's hooks:
/// its rings by channel id.
pub(super) fn decls(names: CView<'_>) -> String {
    let mut table = String::new();
    for (chan, end, at) in names.ends() {
        let (Some(buffer), Some(ring)) = (&names.view.chan(chan).buffer, of(names, chan)) else {
            continue;
        };
        // Not filib's.
        if buffer.by.is_some() {
            continue;
        }
        let m = &names.view.tenv.mappings[buffer.mapping(end)];
        let _ = writeln!(
            table,
            "    [{}] = {{ (void *){:#x}, {}u, {}u }}, /* {} in `{}` */",
            at.id,
            m.vaddr,
            ring.capacity,
            ring.slot_size,
            names.c_chan(chan),
            m.name
        );
    }
    let calls = if table.is_empty() { "" } else { CALLS };
    let table = if table.is_empty() {
        "{{0}}".to_owned()
    } else {
        format!("{{\n{table}}}")
    };
    let pancake = if has_pancake(names) { PANCAKE } else { "" };
    format!("{calls}{HOOKS}const struct fi_ring fic_rings[64] = {table};\n\n{pancake}")
}

/// `c!e`: `val`, evaluated once, sent by filib (which notifies if it went
/// in). A scalar payload traces the sent value; any other traces 0.
pub(super) fn send(
    names: CView<'_>,
    chan: ChanId,
    _ring: &Ring,
    payload: &Ty,
    val: &str,
    scalar: bool,
) -> String {
    let channel = names.c_chan(chan);
    let tenv = names.view.tenv;
    // A scalar, by the ring's sizing: it crosses as a word.
    if let Some(q) = pancake(names, chan) {
        return format!(
            "{{\n    {} = {val};\n    fic_trace(FIC_EV_SEND, {channel}, (uint64_t)fic_v);\n    \
             (void)fic_pnk_send({channel}, {q}, (uint64_t)fic_v);\n}}\n",
            c_decl(tenv, payload, "fic_v")
        );
    }
    let array = matches!(payload, Ty::Array { .. });
    // A value with padding goes through a zeroed buffer, field by field, so
    // none of this PD's stack reaches the shared ring (see `copy`). The
    // buffer is static: a second copy of a large value beside `fic_v` would
    // overflow the PD's stack, and a PD runs one handler at a time.
    if copy::padded(tenv, payload) {
        let (hold, src, seen) = if array {
            (String::new(), format!("({val})"), "0")
        } else {
            (
                format!("    {} = {val};\n", c_decl(tenv, payload, "fic_v")),
                "fic_v".to_string(),
                if scalar { "(uint64_t)fic_v" } else { "0" },
            )
        };
        let mut out = format!(
            "{{\n{hold}    fic_trace(FIC_EV_SEND, {channel}, {seen});\n    \
             static char fic_b[{}];\n    \
             __builtin_memset(fic_b, 0, sizeof fic_b);\n",
            bytes(tenv, payload)
        );
        for line in copy::fields(tenv, payload, &src, "fic_b").lines() {
            let _ = writeln!(out, "    {line}");
        }
        let _ = write!(
            out,
            "    (void)fi_send({channel}, fic_b, sizeof fic_b);\n}}\n"
        );
        return out;
    }
    // An array is its own address, and has no value to hold.
    if array {
        return format!(
            "fic_trace(FIC_EV_SEND, {channel}, 0);\n\
             (void)fi_send({channel}, &({val}), sizeof({val}));\n"
        );
    }
    let seen = if scalar { "(uint64_t)fic_v" } else { "0" };
    format!(
        "{{\n    {} = {val};\n    fic_trace(FIC_EV_SEND, {channel}, {seen});\n    \
         (void)fi_send({channel}, &fic_v, sizeof fic_v);\n}}\n",
        c_decl(tenv, payload, "fic_v")
    )
}

/// `c.ready`: `c`'s ring holds a value, read as `reads` says.
pub(super) fn ready(names: CView<'_>, chan: ChanId, reads: Reads) -> String {
    let channel = names.c_chan(chan);
    let (look, ask) = (READY.name, ASK.name);
    match (reads, pancake(names, chan)) {
        (Reads::Seen, _) => format!("fic_ready_{channel}"),
        (Reads::Look, None) => format!("fi_ready({channel})"),
        (Reads::Ask, None) => format!("fi_ready_or_ask({channel})"),
        (Reads::Look, Some(q)) => format!("({look}({q}) != 0)"),
        (Reads::Ask, Some(q)) => format!("({ask}({q}) != 0)"),
    }
}

/// `c?x`'s test: take the head into `binder` (or drop it if `c?` binds
/// none); true if there was one.
pub(super) fn recv(names: CView<'_>, chan: ChanId, _ring: &Ring, binder: Option<&str>) -> String {
    let channel = names.c_chan(chan);
    match (binder, pancake(names, chan)) {
        (Some(var), None) => format!("fi_recv({channel}, &{var}, sizeof {var})"),
        (None, None) => format!("fi_recv({channel}, NULL, 0)"),
        (Some(var), Some(q)) => format!("fic_pnk_recv({q}, &{var}, sizeof {var})"),
        (None, Some(q)) => format!("fic_pnk_recv({q}, NULL, 0)"),
    }
}

#[cfg(test)]
mod tests {
    use super::{ASK, CALLS, HIDDEN, HOOKS, PANCAKE, READY};
    use crate::foreign::pnk::ring::{SEND, TAKE};

    /// The unit declares the four functions a ring file exports, by the
    /// names fic holds it to, each with its words.
    #[test]
    fn the_unit_declares_the_ring_file_s_four_functions() {
        for f in [SEND, READY, ASK, TAKE] {
            let words = vec!["uint64_t"; f.arity]
                .iter()
                .zip(["q", "cap", "v"])
                .map(|(ty, name)| format!("{ty} {name}"))
                .collect::<Vec<_>>()
                .join(", ");
            let decl = format!("uint64_t {}({words});", f.name);
            assert!(PANCAKE.contains(&decl), "{decl}");
        }
    }

    /// Every call and hook a unit declares is one the image build hides.
    #[test]
    fn every_declared_call_is_hidden() {
        for line in CALLS
            .lines()
            .chain(HOOKS.lines())
            .filter(|l| l.starts_with("bool ") || l.starts_with("void "))
        {
            let call = line.split('(').next().unwrap().rsplit(' ').next().unwrap();
            assert!(HIDDEN.contains(&call), "{call}");
        }
    }
}
