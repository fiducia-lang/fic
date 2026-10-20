//! `tast → ccfg`: each program's entry points flattened into its graphs
//! (`flatten.rs`).

use anyhow::Result;

use crate::microkit::EntryPoints;
use crate::tast::Tast;

use super::flatten::to_ccfg;
use super::system::{Orchestration, System};

/// Every program's graphs.
///
/// # Errors
///
/// A program with processes that does not bind both Microkit entry
/// points.
pub fn build(tast: &Tast) -> Result<System> {
    let programs = tast
        .programs
        .iter_enumerated()
        .map(|(pd, program)| {
            if program.processes.is_empty() {
                return Ok(None);
            }
            let entries = EntryPoints::resolve(&tast.pds[pd].name, &program.entries)?;
            Ok(Some(Orchestration {
                init: to_ccfg(program, entries.init),
                notified: to_ccfg(program, entries.notified),
            }))
        })
        .collect::<Result<_>>()?;
    Ok(System { programs })
}
