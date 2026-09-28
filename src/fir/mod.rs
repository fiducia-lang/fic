//! Fir — the Fiducia intermediate representation between the `.fi` AST
//! and all backends.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`] (communicating control-flow graph). The
//! `Process → Ccfg` lowering is a later pass.

pub mod ccfg;

pub use ccfg::{Ccfg, Location, LocationId, Orchestration, Transition};
