//! A `Sync Chan<T>`'s value in the message registers ([`send`], [`recv`]),
//! as `ccfg`'s [`Message`] sized it: copied field by field (`copy`) into
//! `words` zeroed `uint64_t`s, set with `microkit_mr_set` before the call,
//! read back with `microkit_mr_get` in `protected()`. `__builtin_memcpy` needs no prototype; filib's
//! `memcpy` is there if the compiler calls it.

use std::fmt::Write as _;

use crate::base::ChanId;
use crate::ccfg::Message;
use crate::foreign::c::header::c_decl;
use crate::tast::Ty;

use super::copy;
use super::names::CView;

/// `chan`'s message, if it is a `Sync Chan<T>`.
pub(super) fn of(names: CView<'_>, chan: ChanId) -> Option<&Message> {
    names.messages[chan].as_ref()
}

/// `c!e`: `val` into the message registers, then the call.
pub(super) fn send(
    names: CView<'_>,
    chan: ChanId,
    message: &Message,
    payload: &Ty,
    val: &str,
    scalar: bool,
) -> String {
    let channel = names.c_chan(chan);
    let words = message.words;
    // An array is its own address, and has no value to hold.
    let (hold, from, seen) = if matches!(payload, Ty::Array { .. }) {
        (String::new(), format!("({val})"), "0")
    } else {
        let hold = format!(
            "    {} = {val};\n",
            c_decl(names.view.tenv, payload, "fic_v")
        );
        let seen = if scalar { "(uint64_t)fic_v" } else { "0" };
        (hold, "fic_v".to_string(), seen)
    };
    // Field by field, so no padding reaches the receiver (see `copy`).
    let copy = copy::fields(names.view.tenv, payload, &from, "fic_p");
    let mut out = format!(
        "{{\n{hold}    uint64_t fic_mr[{words}] = {{0}};\n    \
         char *fic_p = (char *)fic_mr;\n"
    );
    for line in copy.lines() {
        let _ = writeln!(out, "    {line}");
    }
    let _ = writeln!(out, "    fic_trace(FIC_EV_SEND, {channel}, {seen});");
    for i in 0..words {
        let _ = writeln!(out, "    microkit_mr_set({i}, fic_mr[{i}]);");
    }
    let _ = write!(
        out,
        "    (void)microkit_ppcall((microkit_channel){channel}, microkit_msginfo_new(0, {words}));\n}}\n"
    );
    out
}

/// `c?x` in `protected()`: the message registers into `binder`, if any.
pub(super) fn recv(message: &Message, binder: Option<&str>) -> String {
    let Some(var) = binder else {
        return String::new();
    };
    let words = message.words;
    let mut out = format!("uint64_t fic_mr[{words}];\n");
    for i in 0..words {
        let _ = writeln!(out, "fic_mr[{i}] = microkit_mr_get({i});");
    }
    let _ = writeln!(out, "__builtin_memcpy(&{var}, fic_mr, {});", message.bytes);
    out
}
