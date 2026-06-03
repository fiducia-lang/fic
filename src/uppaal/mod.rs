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

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use crate::parser::types::{PrimitiveType, Type};
use crate::parser::Fiducia;

mod ir;
mod lower;
mod xml;

/// Emit a UPPAAL model (`<output>.xml`) and a companion query file
/// (`<output>.q`) for the given Fiducia project.
///
/// `xml_path` is the model destination. The query file is written
/// alongside with the same basename, and contains:
///
/// - `A[] not deadlock` — the headline deadlock-freedom check.
/// - For every PD that owns a top-level `bool` variable, a
///   reachability sanity query `E<> <pd>.<var>` proving the PD can
///   reach the "active" state.
/// - A fairness/liveness query `<pd>.<head_process> --> <pd>.<var>`
///   per PD, included even though UPPAAL's interleaving semantics
///   admits traces that starve individual PDs (the standard
///   "expected to fail without explicit fairness" convention used by
///   the hand-written echo-server reference).
pub fn emit(fiducia: &Fiducia, xml_path: &str) -> Result<()> {
    let nta = lower::lower(fiducia);
    let xml_string = xml::serialize(&nta);
    std::fs::write(xml_path, xml_string)
        .with_context(|| format!("Failed to write UPPAAL XML to {xml_path}"))?;

    let q_path = Path::new(xml_path).with_extension("q");
    let q_string = build_query_file(fiducia);
    std::fs::write(&q_path, q_string)
        .with_context(|| format!("Failed to write query file to {}", q_path.display()))?;

    Ok(())
}

/// Build the `.q` query file contents for a project.
fn build_query_file(fiducia: &Fiducia) -> String {
    let mut q = String::new();
    q.push_str("/* Q1. Deadlock-freedom — the headline check. */\n");
    q.push_str("A[] not deadlock\n");

    // Per-PD (pd_name, bool_var_name, head_process_name) triples for
    // every PD that owns at least one top-level `bool` variable.
    // Philosophers' `bool eating` is the canonical case.
    let triples: Vec<(String, String, String)> = fiducia
        .programs
        .iter()
        .filter_map(|pd_prog| {
            let bool_var = pd_prog
                .program
                .vars
                .iter()
                .find(|v| matches!(v.type_name, Type::Primitive(PrimitiveType::Bool)))?;
            let head_proc = pd_prog.program.processes.first()?;
            Some((
                pd_prog.pd_name.clone(),
                bool_var.var_name.clone(),
                head_proc.name.clone(),
            ))
        })
        .collect();

    if !triples.is_empty() {
        q.push_str("\n/* Q2. Reachability sanity — each PD with a boolean activity flag\n");
        q.push_str("   can reach the active state. Rules out a vacuously deadlock-free\n");
        q.push_str("   model in which no PD ever progresses. */\n");
        for (pd, var, _) in &triples {
            writeln!(q, "E<> {pd}.{var}").unwrap();
        }

        q.push_str("\n/* Q3. Fairness / liveness — once a PD reaches the head of its\n");
        q.push_str("   entry process it eventually reaches its active state.\n");
        q.push_str("   EXPECTED TO FAIL without process fairness annotations:\n");
        q.push_str("   UPPAAL's interleaving semantics admits traces that starve\n");
        q.push_str("   any single PD. Included to flag the gap; a real liveness\n");
        q.push_str("   story needs explicit fairness modelling or scheduler\n");
        q.push_str("   instrumentation. */\n");
        for (pd, var, head) in &triples {
            writeln!(q, "{pd}.{head} --> {pd}.{var}").unwrap();
        }
    }

    q
}
