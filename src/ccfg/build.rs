//! `tast → ccfg`: each program's entry points flattened into its graphs
//! (`flatten.rs`), each buffered channel's ring sized (`ring.rs`), and each
//! typed `Sync` channel's message (`message.rs`).

use anyhow::Result;

use crate::microkit::EntryPoints;
use crate::tast::Tast;

use super::flatten::to_ccfg;
use super::message::messages;
use super::ring::rings;
use super::system::{Orchestration, System};

/// Every program's graphs, and every channel's ring.
///
/// # Errors
///
/// A program that does not bind both Microkit entry points (the front
/// end rejects it first); a channel whose region holds no ring of its
/// payload; a `Sync` channel's value that does not fit its message.
pub fn build(tast: &Tast) -> Result<System> {
    let Tast { tenv, bodies } = tast;
    let programs = bodies
        .iter_enumerated()
        .map(|(pd, body)| {
            let entries = EntryPoints::resolve(&tenv.pds[pd].name, &body.entries)?;
            Ok(Orchestration {
                init: to_ccfg(body, entries.init),
                notified: to_ccfg(body, entries.notified),
                protected: entries.protected.map(|p| to_ccfg(body, p)),
            })
        })
        .collect::<Result<_>>()?;
    let (rings, warnings) = rings(tenv)?;
    if !warnings.is_empty() {
        eprintln!("{warnings}");
    }
    let messages = messages(tenv)?;
    Ok(System {
        programs,
        rings,
        messages,
    })
}
