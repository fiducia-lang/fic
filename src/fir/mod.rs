//! Fir — the Fiducia intermediate representation between the `.fi` AST
//! and all backends.
//!
//! An [`Orchestration`] is one protection domain's full behaviour,
//! spanning all of its bound Microkit entry points. Each entry point's
//! behaviour is a [`Ccfg`] (communicating control-flow graph); `flatten`
//! is the `Process → Ccfg` lowering.
//!
//! The [`Ccfg`] is the object `Lean4CoreFi`'s `Ccfg.lean` formalises:
//! anonymous numbered locations, at most one event per edge, event-less
//! guarded edges to exits, one invocation per graph. `flatten` is its
//! `Proc.lower`/`toCcfg` on fic's AST — one edge per event, head `0`, exit
//! `1`; the first reference to a helper process lowers its body in place
//! (μ), a reference to a process being lowered is a back-edge (X), and a
//! reference to the entry process ends the invocation. It assumes
//! `pass::welltyped`'s checks: a lowered process is referenced only in tail
//! position, and no receive heads a branch under a `default`.

pub mod ccfg;
pub mod flatten;

pub use ccfg::{Ccfg, Edge, LocalLabel, LocationId, Orchestration};
pub use flatten::{flatten, flatten_pd, HANG};
