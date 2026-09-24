//! UPPAAL timed-automata emit mode.
//!
//! Lowers the validated `Fiducia` AST to a UPPAAL Network of Timed
//! Automata (NTA) and serialises it to flat-system-1.5 XML.
//!
//! Queries are **user-authored**: which properties matter is
//! application-dependent, so `fic` emits only the model. Write a `.q`
//! file against the emitted automata (e.g. `A[] not deadlock`) and run
//! it with `fire verify` or `verifyta` directly.
//!
//! Pipeline placement (parallel to `dot` / `xml` / `img`, bypassing
//! `sdf.rs` since UPPAAL is a verification artefact):
//!
//! ```text
//! discover → parse → validate → typecheck → lower → emit
//!                                          └────→ uppaal::emit
//! ```
//!
//! See issue #102 for the full translation scheme.

use anyhow::{Context, Result};

use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;

mod ir;
mod lower;
mod xml;

/// Emit a UPPAAL model (`<output>.xml`) for the given Fiducia project.
pub fn emit(table: &SymbolTable<'_>, env: &ConstEnv, xml_path: &str) -> Result<()> {
    let nta = lower::lower(table, env)?;
    let xml_string = xml::serialize(&nta);
    std::fs::write(xml_path, xml_string)
        .with_context(|| format!("Failed to write UPPAAL XML to {xml_path}"))?;
    Ok(())
}
