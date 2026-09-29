//! UPPAAL timed-automata emit mode.
//!
//! Prints each PD's `fir::Orchestration` (the Ccfg of each entry point,
//! from `fir::flatten_pd`) as one template of a UPPAAL Network of Timed
//! Automata (NTA) — `init` once, then the `notified` loop — and
//! serialises the network to flat-system-1.5 XML.
//!
//! Queries are **user-authored**: which properties matter is
//! application-dependent, so `fic` emits only the model. Write a `.q`
//! file against the emitted automata (e.g. `A[] not deadlock`) and run
//! it with `fire verify` or `verifyta` directly.
//!
//! Within the module: `lower` builds the `xta` model (the network, and its
//! declarations and labels in XTA, the language UPPAAL reads) from each PD's
//! Ccfg, `contract` renders the PD's code and the contracts it calls into,
//! and `xml` prints it.
//!
//! Pipeline placement (parallel to `dot` / `xml` / `img`, bypassing
//! `sdf.rs` since UPPAAL is a verification artefact):
//!
//! ```text
//! discover → parse → front end → typecheck → codegen → emit
//!                                          └────→ flatten → uppaal::emit
//! ```
//!
//! See issue #102 for the full translation scheme.

use anyhow::{Context, Result};

use crate::foreign::contract::ContractTable;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;

mod contract;
mod lower;
#[cfg(test)]
mod testing;
mod xml;
mod xta;

/// Emit a UPPAAL model (`<output>.xml`) for the given Fiducia project,
/// declaring one function per `contracts` entry for calls into Pancake
/// imports to use (see `crate::foreign::pnk`); an empty table leaves every
/// foreign call opaque.
pub fn emit(
    table: &SymbolTable<'_>,
    env: &ConstEnv,
    contracts: &ContractTable,
    xml_path: &str,
) -> Result<()> {
    let xml_string = render(table, env, contracts)?;
    std::fs::write(xml_path, xml_string)
        .with_context(|| format!("Failed to write UPPAAL XML to {xml_path}"))
}

/// Render the UPPAAL model as flat-system-1.5 XML.
///
/// Pure: no I/O. `emit` is this plus one `fs::write`; the benchmark times
/// this function so file-system noise stays out of its samples (#358).
pub fn render(
    table: &SymbolTable<'_>,
    env: &ConstEnv,
    contracts: &ContractTable,
) -> Result<String> {
    let nta = lower::lower(table, env, contracts)?;
    Ok(xml::serialize(&nta))
}
