//! Each typed `Sync` channel's message ([`messages`]): its value, by copy, in
//! the message registers of the protected procedure call. A lowering, like
//! the rings, so it is sized here; a value that does not fit is an error.
//!
//! The limit is seL4's: `microkit_mr_set` is `seL4_SetMR`, which writes the
//! IPC buffer, and the kernel copies up to `seL4_MsgMaxLength` words, the
//! first `seL4_FastMessageRegisters` (4 on `AArch64`) in registers.

use serde::Serialize;

use crate::ast::ChannelKind;
use crate::base::{ChanId, IdVec};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::TyEnv;

use super::ring::{bytes, named};

/// seL4's `seL4_MsgMaxLength`: the words one message carries.
pub const MAX_WORDS: u64 = 120;

/// A message register's bytes.
const WORD_BYTES: u64 = 8;

/// `bytes` of value in `words` message registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Message {
    /// The value's bytes, at least one.
    pub bytes: u64,
    /// ⌈bytes / 8⌉, 1 to [`MAX_WORDS`].
    pub words: u64,
}

/// Every channel's message, `None` unless it is a `Sync Chan<T>`.
///
/// # Errors
///
/// A value with no bytes, or more than [`MAX_WORDS`] words, each at its
/// channel.
pub fn messages(tenv: &TyEnv) -> Result<IdVec<ChanId, Option<Message>>, Diagnostics> {
    let mut errors = Vec::new();
    let messages = tenv
        .chans
        .iter()
        .map(|ch| {
            let payload = ch
                .payload
                .as_ref()
                .filter(|_| ch.kind == ChannelKind::SyncUni)?;
            let size = bytes(tenv, payload);
            let words = size.div_ceil(WORD_BYTES);
            let name = named(tenv, payload);
            let fault = if size == 0 {
                Some(format!(
                    "'{name}' has no bytes: a message carries at least one"
                ))
            } else if words > MAX_WORDS {
                Some(format!(
                    "'{name}' is {size} bytes, {words} message registers: a `Sync` channel's value \
                     fits in seL4's {MAX_WORDS} ({} bytes)",
                    MAX_WORDS * WORD_BYTES
                ))
            } else {
                None
            };
            if let Some(m) = fault {
                errors.push(Diagnostic::at(
                    format!("channel '{}': {m}", ch.name),
                    ch.span.clone(),
                    tenv.file.clone(),
                ));
                return None;
            }
            Some(Message { bytes: size, words })
        })
        .collect();
    Diagnostics::finish(errors, messages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::Idx;
    use crate::tast::env::built;

    fn messages_of(decls: &str, ty: &str) -> Result<Option<Message>, String> {
        let fis = format!(
            "{decls}\nProtectionDomain a(1);\nProtectionDomain b(2);\n\
             Sync Chan<{ty}> c = a --> b;"
        );
        let tenv = built(&fis, &[]).expect("builds").0.tenv;
        messages(&tenv)
            .map(|m| m[ChanId::new(0)])
            .map_err(|d| d.0[0].message().to_owned())
    }

    #[test]
    fn a_value_takes_its_words() {
        let ok = |decls: &str, ty: &str, bytes: u64, words: u64| {
            assert_eq!(
                messages_of(decls, ty),
                Ok(Some(Message { bytes, words })),
                "{ty}"
            );
        };
        ok("", "uint8", 1, 1);
        ok("", "int64", 8, 1);
        ok("struct Req { a: int32; b: int64; }", "Req", 16, 2);
        // Past the 4 words seL4 passes in registers, the IPC buffer takes the rest.
        ok("struct Five { w: int64[4]; x: uint8; }", "Five", 40, 5);
        ok("struct Most { w: int64[120]; }", "Most", 960, 120);
    }

    #[test]
    fn a_value_past_sel4s_message_is_rejected() {
        let over = "struct Over { w: int64[120]; x: uint8; }";
        let err = messages_of(over, "Over").unwrap_err();
        assert!(
            err.contains(
                "channel 'c': 'Over' is 968 bytes, 121 message registers: a `Sync` channel's \
                 value fits in seL4's 120 (960 bytes)"
            ),
            "{err}"
        );
    }

    #[test]
    fn an_untyped_sync_channel_has_no_message() {
        let tenv = built(
            "ProtectionDomain a(1);\nProtectionDomain b(2);\nSync Chan c = a --> b;",
            &[],
        )
        .expect("builds")
        .0
        .tenv;
        assert_eq!(messages(&tenv).unwrap()[ChanId::new(0)], None);
    }
}
