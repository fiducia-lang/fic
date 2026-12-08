//! The communicating control-flow graph (Ccfg), the IR every backend
//! reads.
//!
//! A [`System`] is the project's graphs: per program with processes an
//! [`system::Orchestration`], one [`graph::Ccfg`] per bound Microkit
//! entry point, its guards and labels `tast`'s nodes, and each buffered
//! channel's [`Ring`] and each typed `Sync` channel's [`Message`]; [`build`]
//! builds it from `tast`, and the backends
//! read it.

pub mod build;
mod flatten;
pub(crate) use flatten::{is_skip, pend_guard};
pub mod graph;
pub mod message;
pub mod ready;
pub mod ring;
pub mod steps;
pub mod system;

pub use build::build;
pub use message::Message;
pub use ring::Ring;
pub use system::System;
