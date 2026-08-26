//! Fir — the Fiducia intermediate representation between the `.fi` AST
//! and all backends.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`] (Communicating Control-Flow Graph) — see
//! `ccfg` for the type definitions and the design rationale. [`flatten`]
//! is the `Process → Ccfg` lowering pass that populates them.

pub mod ccfg;
pub mod flatten;

pub use ccfg::{Ccfg, Location, LocationId, Orchestration, Transition};
pub use flatten::{flatten, flatten_pd};
