//! Fir — the Fiducia intermediate representation between the `.fi` AST
//! and all backends.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`] (communicating control-flow graph). Each IR is
//! one file holding its nodes and the lowering that builds it: `ccfg.rs`
//! has the graph and `flatten`, the `Process → Ccfg` lowering.

pub mod ccfg;

pub use ccfg::{flatten, flatten_pd, Ccfg, Edge, LocalLabel, LocationId, Orchestration, HANG};
