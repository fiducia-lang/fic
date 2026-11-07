//! The middle end ([`middle_end`]): the typed AST lowered to every program's
//! graphs, and the checks and passes over them. The backends read what it
//! returns.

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
