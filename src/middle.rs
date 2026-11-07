//! The middle end: the typed AST, once [`front_end`](crate::frontend::front_end)
//! has accepted it, lowered to every program's graphs ([`middle_end`]), and
//! the checks that read those graphs, printing the progress line. The
//! backends read what it returns. Passes over the Ccfg, such as future
//! optimisations, belong here too.
//!
//! The graph checks are `wfcheck`'s: on the notified graph the head and the
//! choices are plain out-edges, which flatten has computed (`wfcheck`'s
//! module doc). A finding is a warning.

use anyhow::Result;

use crate::ccfg::{build, System};
use crate::error::Diagnostics;
use crate::tast::Tast;
use crate::wfcheck::check_graphs;

/// Every program's graphs, with the notified ones checked.
///
/// # Errors
///
/// A program that does not bind both Microkit entry points (the front end
/// rejects it first).
pub fn middle_end(tast: &Tast) -> Result<System> {
    let system = build(tast)?;
    Diagnostics::warn(check_graphs(tast, &system));
    eprintln!("  \u{2713} Built the graphs and checked the notified ones (receive-headed, receives at the head only, guarded choices)");
    Ok(system)
}
