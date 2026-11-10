//! A buffered channel in the unit, on filib's ring. Each buffered end is a
//! static `const struct fi_ring` with the middle end's [`Ring`]; the calls
//! take it by pointer and are declared after the unit's imports.
//! - `c!e` goes through `fi_send`, which notifies only if it was enqueued.
//! - `c?x` is enabled when `fi_recv` takes a value, whatever notification
//!   woke the PD; `machine.rs` loops, so the PD drains the ring.

use std::fmt::Write as _;

use crate::base::{ChanId, Endpoint, IdVec};
use crate::ccfg::Ring;
use crate::foreign::c::header::c_decl;
use crate::tast::Ty;

use super::names::CView;

/// filib's ring calls; the image build hides them from foreign code.
pub(crate) const RING_CALLS: [&str; 3] = ["fi_send", "fi_recv", "fic_notify"];

/// filib's `Ring` (`#[repr(C)]`) and its channel calls.
const DECLS: &str = "\
/* A buffered channel (filib): a value in and out by copy. */
struct fi_ring { void *base_address; uint32_t capacity; size_t slot_size; };
bool fi_send(const struct fi_ring *r, uint64_t ch, const void *src, size_t len);
bool fi_recv(const struct fi_ring *r, void *dst, size_t len);
";

/// Microkit's notify hook for filib (`microkit_notify` is inline), in every
/// unit: filib is linked whole into every PD.
const HOOK: &str = "void fic_notify(uint64_t ch) { microkit_notify((microkit_channel)ch); }\n";

/// The C name of `chan`'s ring at this program's end.
fn ring_of(names: CView<'_>, chan: ChanId) -> String {
    format!("fic_ring_{}", names.c_chan(chan))
}

/// Whether `chan` is buffered.
pub(super) fn buffered(names: CView<'_>, chan: ChanId) -> bool {
    names.view.chan(chan).buffer.is_some()
}

/// The buffered channels this program receives on, as C ids.
pub(super) fn receives(names: CView<'_>) -> Vec<String> {
    names
        .ends()
        .filter(|(chan, end, _)| *end == Endpoint::Receiver && buffered(names, *chan))
        .map(|(chan, _, _)| names.c_chan(chan).into_owned())
        .collect()
}

/// The ring calls' prototypes and this program's rings, one per buffered
/// end, if it has one.
pub(super) fn decls(names: CView<'_>, rings: &IdVec<ChanId, Option<Ring>>) -> String {
    let mut out = String::new();
    for (chan, end, _) in names.ends() {
        let (Some(buffer), Some(ring)) = (&names.view.chan(chan).buffer, &rings[chan]) else {
            continue;
        };
        let m = match end {
            Endpoint::Sender => buffer.sender,
            Endpoint::Receiver => buffer.receiver,
        };
        let m = &names.view.tenv.mappings[m];
        let _ = writeln!(
            out,
            "static const struct fi_ring {} = {{ (void *){:#x}, {}u, {}u }}; /* in `{}` */",
            ring_of(names, chan),
            m.vaddr,
            ring.capacity,
            ring.slot_size,
            m.name
        );
    }
    if out.is_empty() {
        format!("{HOOK}\n")
    } else {
        format!("{DECLS}{HOOK}{out}\n")
    }
}

/// `c!e`: `val`, evaluated once, sent by filib (which notifies if it went
/// in). A scalar payload traces the sent value; any other traces 0.
pub(super) fn send(
    names: CView<'_>,
    chan: ChanId,
    payload: &Ty,
    val: &str,
    scalar: bool,
) -> String {
    let channel = names.c_chan(chan);
    let ring = ring_of(names, chan);
    // An array is its own address, and has no value to hold.
    if matches!(payload, Ty::Array { .. }) {
        return format!(
            "fic_trace(FIC_EV_SEND, {channel}, 0);\n\
             (void)fi_send(&{ring}, {channel}, &({val}), sizeof({val}));\n"
        );
    }
    let seen = if scalar { "(uint64_t)fic_v" } else { "0" };
    format!(
        "{{\n    {} = {val};\n    fic_trace(FIC_EV_SEND, {channel}, {seen});\n    \
         (void)fi_send(&{ring}, {channel}, &fic_v, sizeof fic_v);\n}}\n",
        c_decl(names.view.tenv, payload, "fic_v")
    )
}

/// `c?x`'s test: take the head into `binder` (or drop it if `c?` binds
/// none); true if there was one.
pub(super) fn recv(names: CView<'_>, chan: ChanId, binder: Option<&str>) -> String {
    let ring = ring_of(names, chan);
    match binder {
        Some(var) => format!("fi_recv(&{ring}, &{var}, sizeof {var})"),
        None => format!("fi_recv(&{ring}, NULL, 0)"),
    }
}

#[cfg(test)]
mod tests {
    use super::{DECLS, HOOK, RING_CALLS};

    /// Every call a unit declares is one the image build hides.
    #[test]
    fn every_declared_call_is_hidden() {
        for line in DECLS
            .lines()
            .chain(HOOK.lines())
            .filter(|l| l.starts_with("bool ") || l.starts_with("void "))
        {
            let call = line.split('(').next().unwrap().rsplit(' ').next().unwrap();
            assert!(RING_CALLS.contains(&call), "{call}");
        }
    }
}
