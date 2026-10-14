//! The communicating control-flow graph (Ccfg), the IR every backend
//! reads.
//!
//! A [`System`] is the project's graphs: per program with processes an
//! [`system::Orchestration`], one [`label::Graph`] per bound Microkit
//! entry point, its guards and labels `tast`'s nodes; `lower` builds it
//! from `tast`, and the XTA backend reads it. `graph` and `flatten` build
//! the same graphs over `rast`, which the C backend reads.

pub mod flatten;
pub mod graph;
mod graphs;
pub mod label;
pub mod lower;
pub mod system;

pub use flatten::{flatten, flatten_pd};
pub use graph::{Ccfg, Edge, LocalLabel, LocationId, Orchestration, Step};
pub use lower::lower;
pub use system::System;
