//! The XTA backend: the UPPAAL timed-automata model (`--emit=xta`).
//!
//! Prints each PD's `ccfg::Orchestration` (one graph per entry point) as
//! one template of a UPPAAL Network of Timed Automata (NTA) — `init` once,
//! then the `notified` loop — its declarations read from `tast`.
//!
//! Queries are user-authored: which properties matter is
//! application-dependent, so `fic` emits only the model. Write a `.q`
//! file against the emitted automata (e.g. `A[] not deadlock`) and run
//! it with `fire verify` or `verifyta` directly.
//!
//! `transpile` builds the `xta` model (the network, and its declarations and
//! labels in XTA, the language UPPAAL reads) from `tast` and the Ccfg, and
//! `contract` renders the PD's code and the contracts it calls into. The
//! model prints itself as text; `emit::xta` writes it, or pretty-prints it as
//! the GUI's XML.

mod automaton;
mod call;
mod channel;
mod contract;
mod edge;
mod func;
mod irq;
pub mod model;
mod queue;
mod steps;
mod types;
pub mod xta;

pub use xta::Nta;
