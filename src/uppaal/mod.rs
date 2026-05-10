//! UPPAAL timed-automata emit mode.
//!
//! Lowers the validated `Fiducia` AST to a UPPAAL Network of Timed
//! Automata (NTA), serialises it to flat-system-1.5 XML, and writes a
//! companion `.q` query file containing `A[] not deadlock`.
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

use std::path::Path;

use anyhow::{Context, Result};

use crate::parser::Fiducia;

mod ir;
mod lower;
mod xml;

/// Emit a UPPAAL model (`<output>.xml`) and a companion query file
/// (`<output>.q`) for the given Fiducia project.
///
/// `xml_path` is the model destination. The query file is written
/// alongside with the same basename, and contains at minimum the
/// deadlock-freedom query `A[] not deadlock`.
pub fn emit(fiducia: &Fiducia, xml_path: &str) -> Result<()> {
    let nta = lower::lower(fiducia);
    let xml_string = xml::serialize(&nta);
    std::fs::write(xml_path, xml_string)
        .with_context(|| format!("Failed to write UPPAAL XML to {xml_path}"))?;

    let q_path = Path::new(xml_path).with_extension("q");
    let q_string = "A[] not deadlock\n";
    std::fs::write(&q_path, q_string)
        .with_context(|| format!("Failed to write query file to {}", q_path.display()))?;

    Ok(())
}
