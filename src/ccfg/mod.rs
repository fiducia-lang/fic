//! The communicating control-flow graph (Ccfg), the IR every backend
//! reads.
//!
//! A [`System`] is the project's graphs: per program an
//! [`system::Orchestration`], one [`label::Graph`] per bound Microkit
//! entry point, its guards and labels `tast`'s nodes; `lower` builds it
//! from `tast`. `graph` and `flatten`, the same graphs over `rast`, are
//! what the backends still read.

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
