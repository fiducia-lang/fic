//! A buffered channel in the unit: filib's ring (`filib/src/ring.rs`), called
//! where the machine sends and receives. A channel is buffered when it has a
//! region (`via r<T>`); an unbuffered one stays a bare Microkit signal.
//!
//! - **Bind.** `init()` binds each buffered end to its mapping before the
//!   machine runs: the region's `_vaddr` and `_size`, in slots of
//!   [`STRIDE`]`(T)`. Both ends compute the stride from the same `T`.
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

use crate::base::{ChanId, Endpoint};
use crate::foreign::c::header::{c_decl, c_ty};
use crate::tast::Ty;

use super::names::CView;

/// filib's ring calls, and a slot's size: the flag's 8 bytes (`HDR`), then
/// the payload rounded up to 8.
const DECLS: &str = "\
/* A buffered channel's ring (filib): a value in and out by copy. */
void fi_bind(uint64_t ch, void *base, size_t size, size_t stride);
bool fi_enq(uint64_t ch, const void *src, size_t len);
bool fi_deq(uint64_t ch, void *dst, size_t len);
bool fi_is_empty(uint64_t ch);
#define FIC_STRIDE(T) (8u + ((sizeof(T) + 7u) & ~(size_t)7u))
";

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

/// The ring calls' prototypes, if the program has a buffered end.
pub(super) fn decls(names: CView<'_>) -> String {
    let any = names.ends().any(|(chan, _, _)| buffered(names, chan));
    if any {
        format!("{DECLS}\n")
    } else {
        String::new()
    }
}

/// `fi_bind` for each buffered end, to run first in `init()`.
pub(super) fn binds(names: CView<'_>) -> String {
    let mut out = String::new();
    for (chan, end, _) in names.ends() {
        let channel = names.view.chan(chan);
        let (Some(buffer), Some(payload)) = (&channel.buffer, &channel.payload) else {
            continue;
        };
        let m = match end {
            Endpoint::Sender => buffer.sender,
            Endpoint::Receiver => buffer.receiver,
        };
        let m = &names.view.tenv.mappings[m];
        let _ = writeln!(
            out,
            "    fi_bind({}, (void *){}, {}, FIC_STRIDE({}));",
            names.c_chan(chan),
            names.c_mapping(m, "vaddr"),
            names.c_mapping(m, "size"),
            c_ty(names.view.tenv, payload)
        );
    }
    out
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
    let notify = format!("microkit_notify((microkit_channel){channel});");
    // An array is its own address, and has no value to hold.
    if matches!(payload, Ty::Array { .. }) {
        return format!(
            "fic_trace(FIC_EV_SEND, {channel}, 0);\n\
             if (fi_enq({channel}, &({val}), sizeof({val}))) {{\n    {notify}\n}}\n"
        );
    }
    let seen = if scalar { "(uint64_t)fic_v" } else { "0" };
    format!(
        "{{\n    {} = {val};\n    fic_trace(FIC_EV_SEND, {channel}, {seen});\n    \
         if (fi_enq({channel}, &fic_v, sizeof fic_v)) {{\n        {notify}\n    }}\n}}\n",
        c_decl(names.view.tenv, payload, "fic_v")
    )
}

/// `c?x` on a buffered channel: the head copied into `binder`, a C
/// variable of the payload type, or dropped if `c?` binds none.
pub(super) fn recv(names: CView<'_>, chan: ChanId, binder: Option<&str>) -> String {
    let channel = names.c_chan(chan);
    match binder {
        Some(var) => format!("(void)fi_deq({channel}, &{var}, sizeof {var});\n"),
        None => {
            format!("{{\n    uint8_t fic_sink;\n    (void)fi_deq({channel}, &fic_sink, 0);\n}}\n")
        }
    }
}

/// The arm's test for a receive on a buffered channel.
pub(super) fn ready(names: CView<'_>, chan: ChanId) -> String {
    format!("!fi_is_empty({})", names.c_chan(chan))
}
