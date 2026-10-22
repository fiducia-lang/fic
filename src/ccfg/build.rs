//! `tast → ccfg`: each program's entry points flattened into its graphs
//! (`flatten.rs`).

use anyhow::Result;

use crate::microkit::EntryPoints;
use crate::tast::{Bodies, TyEnv};

use super::flatten::to_ccfg;
use super::system::{Orchestration, System};

/// Every program's graphs.
///
/// # Errors
///
/// A program that does not bind both Microkit entry points (the front
/// end rejects it first).
pub fn build(tenv: &TyEnv, bodies: &Bodies) -> Result<System> {
    let programs = bodies
        .programs
        .iter_enumerated()
        .map(|(pd, program)| {
            let decls = &tenv.programs[pd];
            let entries = EntryPoints::resolve(&tenv.pds[pd].name, &decls.entries)?;
            Ok(Orchestration {
                init: to_ccfg(decls, program, entries.init),
                notified: to_ccfg(decls, program, entries.notified),
            })
        })
        .collect::<Result<_>>()?;
    Ok(System { programs })
}
