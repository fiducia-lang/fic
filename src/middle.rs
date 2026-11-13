//! The middle end ([`middle`]): the typed AST lowered to every program's
//! graphs, and the checks and passes over them. The backends read what it
//! returns.

use anyhow::Result;

use crate::ccfg::{build, System};
use crate::error::Diagnostics;
use crate::tast::Tast;
use crate::wfcheck::{check_graphs, check_protected};

/// Every program's graphs, with the notified ones checked.
///
/// # Errors
///
/// A program that does not bind both Microkit entry points (the front end
/// rejects it first); a `Sync` channel received outside a run-to-completion
/// `protected` head.
pub fn middle(tast: &Tast) -> Result<System> {
    let system = build(tast)?;
    check_protected(tast, &system)?;
    Diagnostics::warn(check_graphs(tast, &system));
    eprintln!("  \u{2713} Built the graphs and checked them (notified: receive-headed, receives at the head only; notified and protected: guarded choices)");
    Ok(system)
}
