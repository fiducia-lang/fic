//! Each typed `Sync` channel's message ([`messages`]): its value, by copy, in
//! the message registers of the protected procedure call. A lowering, like
//! the rings, so it is sized here; a value that does not fit is an error.

use serde::Serialize;

use crate::ast::ChannelKind;
use crate::base::{ChanId, IdVec};
use crate::error::{Diagnostic, Diagnostics};
use crate::tast::TyEnv;

use super::ring::{bytes, named};

/// The message registers seL4 passes in hardware registers on `AArch64`
/// (`seL4_FastMessageRegisters`): a value fits in these or is rejected.
pub const MAX_WORDS: u64 = 4;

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
                     fits in {MAX_WORDS} ({} bytes)",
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
        assert_eq!(
            messages_of("", "uint8"),
            Ok(Some(Message { bytes: 1, words: 1 }))
        );
        assert_eq!(
            messages_of("", "int64"),
            Ok(Some(Message { bytes: 8, words: 1 }))
        );
        let pair = "struct Req { a: int32; b: int64; }";
        assert_eq!(
            messages_of(pair, "Req"),
            Ok(Some(Message {
                bytes: 16,
                words: 2
            }))
        );
        let four = "struct Four { w: int64[4]; }";
        assert_eq!(
            messages_of(four, "Four"),
            Ok(Some(Message {
                bytes: 32,
                words: 4
            }))
        );
    }

    #[test]
    fn a_value_past_four_words_is_rejected() {
        let five = "struct Five { w: int64[4]; x: uint8; }";
        let err = messages_of(five, "Five").unwrap_err();
        assert!(
            err.contains("channel 'c': 'Five' is 40 bytes, 5 message registers"),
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
