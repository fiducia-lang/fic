//! Fiducia AST → UPPAAL NTA lowering.
//!
//! Two passes:
//! 1. Collect channels and emit global declarations.
//! 2. Walk each PD's `Process:` declarations into a template subgraph.
//!
//! Translation scheme summary (see #102 for the full table):
//! - Bidirectional unbuffered `Chan` → native UPPAAL `chan c;`
//! - Buffered `Async Chan via N` → `int[0,N] c_buf;` counter
//! - Each PD → one `Template`
//! - Computation events → template-local UPPAAL functions; edges that
//!   prefix on the event carry update label `ev();`
//! - Process algebra (`Skip` / `Div` / `Prefix` / `Seq` / `Choice` /
//!   `Guard` / `ProcessRef`) → location/transition graph

use crate::parser::Fiducia;

use super::ir::Nta;

/// Lower a validated Fiducia project to a UPPAAL NTA.
pub fn lower(_fiducia: &Fiducia) -> Nta {
    // Stub: real translation lands across the next few commits.
    Nta::default()
}
