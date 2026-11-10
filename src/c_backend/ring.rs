//! A buffered channel in the unit, on filib's ring. Each buffered end is a
//! static `const struct fi_ring` with the middle end's [`Ring`]; the calls
//! take it by pointer and are declared after the unit's imports.
//! - `c!e` copies `e` in and notifies only if it was enqueued (else Loss).
//! - `c?x` is enabled while the ring is non-empty, whatever notification
//!   woke the PD; `machine.rs` loops, so the PD drains the ring.

use std::fmt::Write as _;

use crate::base::{ChanId, Endpoint, IdVec};
use crate::ccfg::Ring;
use crate::foreign::c::header::c_decl;
use crate::tast::Ty;

use super::names::CView;

/// filib's ring calls; the image build hides them from foreign code.
pub(crate) const RING_CALLS: [&str; 4] = ["fi_enq", "fi_deq", "fi_is_full", "fi_is_empty"];

/// filib's `Ring` (`#[repr(C)]`) and its calls.
const DECLS: &str = "\
/* A buffered channel's ring (filib): a value in and out by copy. */
struct fi_ring { void *base_address; uint32_t capacity; size_t slot_size; };
bool fi_enq(const struct fi_ring *r, const void *src, size_t len);
bool fi_deq(const struct fi_ring *r, void *dst, size_t len);
bool fi_is_empty(const struct fi_ring *r);
";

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
        String::new()
    } else {
        format!("{DECLS}{out}\n")
    }
}

/// `c!e` on a buffered channel: copy `val`, a C expression of the payload
/// type evaluated once, into the ring, and notify if it went in. A scalar
/// payload traces the sent value; any other traces 0.
pub(super) fn send(
    names: CView<'_>,
    chan: ChanId,
    payload: &Ty,
    val: &str,
    scalar: bool,
) -> String {
    let channel = names.c_chan(chan);
    let ring = ring_of(names, chan);
    let notify = format!("microkit_notify((microkit_channel){channel});");
    // An array is its own address, and has no value to hold.
    if matches!(payload, Ty::Array { .. }) {
        return format!(
            "fic_trace(FIC_EV_SEND, {channel}, 0);\n\
             if (fi_enq(&{ring}, &({val}), sizeof({val}))) {{\n    {notify}\n}}\n"
        );
    }
    let seen = if scalar { "(uint64_t)fic_v" } else { "0" };
    format!(
        "{{\n    {} = {val};\n    fic_trace(FIC_EV_SEND, {channel}, {seen});\n    \
         if (fi_enq(&{ring}, &fic_v, sizeof fic_v)) {{\n        {notify}\n    }}\n}}\n",
        c_decl(names.view.tenv, payload, "fic_v")
    )
}

/// `c?x` on a buffered channel: the head copied into `binder`, a C
/// variable of the payload type, or dropped if `c?` binds none.
pub(super) fn recv(names: CView<'_>, chan: ChanId, binder: Option<&str>) -> String {
    let ring = ring_of(names, chan);
    match binder {
        Some(var) => format!("(void)fi_deq(&{ring}, &{var}, sizeof {var});\n"),
        None => {
            format!("{{\n    uint8_t fic_sink;\n    (void)fi_deq(&{ring}, &fic_sink, 0);\n}}\n")
        }
    }
}

/// The arm's test for a receive on a buffered channel.
pub(super) fn ready(names: CView<'_>, chan: ChanId) -> String {
    format!("!fi_is_empty(&{})", ring_of(names, chan))
}

#[cfg(test)]
mod tests {
    use super::{DECLS, RING_CALLS};

    /// Every call a unit declares is one the image build hides.
    #[test]
    fn every_declared_call_is_hidden() {
        for line in DECLS.lines().filter(|l| l.starts_with("bool fi_")) {
            let call = line["bool ".len()..].split('(').next().unwrap();
            assert!(RING_CALLS.contains(&call), "{call}");
        }
    }
}
