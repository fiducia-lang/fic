//! The communicating control-flow graph (Ccfg), the IR every backend
//! reads.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`]; `flatten` is the `Process → Ccfg` lowering.

pub mod flatten;
pub mod graph;

pub use flatten::{flatten, flatten_pd};
pub use graph::{Ccfg, Edge, LocalLabel, LocationId, Orchestration, Step};
