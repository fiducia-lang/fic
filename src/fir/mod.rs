//! Fir — the Fiducia intermediate representation between the `.fi` AST
//! and all backends.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`] (communicating control-flow graph); `flatten`
//! is the `Process → Ccfg` lowering.

pub mod ccfg;
pub mod flatten;

pub use ccfg::{Ccfg, Edge, LocalLabel, LocationId, Orchestration};
pub use flatten::{flatten, flatten_pd, HANG};
