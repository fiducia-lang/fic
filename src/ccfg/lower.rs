//! `tast → ccfg`: each program's entry points flattened into its graphs
//! (`graphs.rs`).

use anyhow::Result;

use crate::microkit::EntryPoints;
use crate::tast::Tast;

use super::graphs::to_graph;
use super::system::{Orchestration, System};

/// Every program's graphs.
///
/// # Errors
///
/// A program with processes that does not bind both Microkit entry
/// points.
pub fn lower(tast: &Tast) -> Result<System> {
    let programs = tast
        .programs
        .iter()
        .map(|program| {
            if program.processes.is_empty() {
                return Ok(None);
            }
            let entries = EntryPoints::from_entries(&tast.pds[program.pd].name, &program.entries)?;
            Ok(Some(Orchestration {
                init: to_graph(program, entries.init),
                notified: to_graph(program, entries.notified),
            }))
        })
        .collect::<Result<_>>()?;
    Ok(System { programs })
}
