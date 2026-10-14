//! `tast → ccfg`: each program's entry points flattened into its graphs
//! (`flatten.rs`).

use anyhow::Result;

use crate::microkit::EntryPoints;
use crate::tast::{Tast, Tcx};

use super::flatten::to_ccfg;
use super::system::{Orchestration, System};

/// Every program's graphs.
///
/// # Errors
///
/// A program with processes that does not bind both Microkit entry
/// points.
pub fn build(tcx: &Tcx, tast: &Tast) -> Result<System> {
    let programs = tast
        .programs
        .iter()
        .zip(tcx.decls.programs.iter())
        .map(|(program, decls)| {
            if program.processes.is_empty() {
                return Ok(None);
            }
            let entries = EntryPoints::resolve(&tcx.decls.pds[decls.pd].name, &decls.entries)?;
            Ok(Some(Orchestration {
                init: to_ccfg(decls, program, entries.init),
                notified: to_ccfg(decls, program, entries.notified),
            }))
        })
        .collect::<Result<_>>()?;
    Ok(System { programs })
}
