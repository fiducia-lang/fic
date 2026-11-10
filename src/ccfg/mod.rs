//! The communicating control-flow graph (Ccfg), the IR every backend
//! reads.
//!
//! A [`System`] is the project's graphs: per program with processes an
//! [`system::Orchestration`], one [`graph::Ccfg`] per bound Microkit
//! entry point, its guards and labels `tast`'s nodes, and each buffered
//! channel's [`Ring`]; [`build`] builds it from `tast`, and the backends
//! read it.

pub mod build;
mod flatten;
pub mod graph;
pub mod ring;
pub mod system;

pub use build::build;
pub use ring::Ring;
pub use system::System;
