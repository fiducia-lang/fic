//! A buffered channel in the unit: filib's ring (`filib/src/ring.rs`), called
//! where the machine sends and receives. A channel is buffered when it has a
//! region (`via r<T>`); an unbuffered one stays a bare Microkit signal.
//!
//! - **Ring.** Each buffered end is a static `const struct fi_ring`, complete
//!   before the PD runs: its mapping's vaddr, and the ring's slot count and
//!   size as the middle end computed them ([`Ring`]), the same
//!   numbers at both ends. Nothing binds it at run time, and the ring calls
//!   take it by pointer, so a call names a ring the unit defines or does
//!   not compile. The ring calls are fic's alone: declared after the
//!   unit's imports, and hidden from the drivers' objects at link time.
//! - **Send** `c!e`: `e` is copied into the ring, and the receiver notified
//!   only if it was enqueued. A lost send (the ring full) notifies no one:
//!   the receiver was already notified for the values that fill it. The
//!   sender goes on either way, as `CoreFi`'s Loss does.
//! - **Receive** `c?x`: enabled while the ring is not empty, whatever
//!   notification woke the PD, and `x` is the head copied out, the slot free.
//!   This is state, not event: a notification is one pending bit, so one
//!   wake-up can cover several values, and a value can wait in the ring until
//!   the PD parks at a receive of it. `machine.rs` loops, so the PD drains
//!   the ring before it returns, and a notification for a ring the PD is not
//!   yet receiving from is not a dropped event.

use std::fmt::Write as _;

use crate::base::{ChanId, Endpoint, IdVec};
use crate::ccfg::Ring;
use crate::foreign::c::header::c_decl;
use crate::tast::Ty;

use super::names::CView;

/// filib's ring calls, which only a unit may call: the image build hides
/// them from foreign code (`microkit/runtime.rs`).
pub(crate) const RING_CALLS: [&str; 4] = ["fi_enq", "fi_deq", "fi_is_full", "fi_is_empty"];

/// filib's ring and the calls a unit makes: `struct fi_ring` is filib's
/// `Ring`, laid out as its `#[repr(C)]` says. Emitted after the unit's
/// imports, so an inlined `.c` import cannot name them.
const DECLS: &str = "\
/* A buffered channel's ring (filib): a value in and out by copy. */
struct fi_ring { void *base_address; uint32_t capacity; size_t slot; };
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
            ring.slot,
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
