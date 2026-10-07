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
//! Ccfg, and `contract` renders the PD's code and the contracts it calls
//! into. The model prints itself as text; `emit::xta` writes it, or lays it
//! out as the GUI's XML.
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

use anyhow::Result;

use crate::foreign::contract::ContractTable;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;

mod contract;
mod lower;
#[cfg(test)]
mod testing;
pub mod xta;

pub use xta::Nta;

/// The UPPAAL model of a Fiducia project, declaring one function per
/// `contracts` entry for calls into Pancake imports to use (see
/// `crate::foreign::pnk`); an empty table leaves every foreign call opaque.
/// `emit::xta` prints it.
///
/// Pure: no I/O, so the benchmark can time it without file-system noise.
pub fn model(table: &SymbolTable<'_>, env: &ConstEnv, contracts: &ContractTable) -> Result<Nta> {
    lower::lower(table, env, contracts)
}
