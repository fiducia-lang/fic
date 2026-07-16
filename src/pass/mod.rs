//! Compilation passes: analysis and checking over the parsed AST.
pub mod data;
pub mod ids;
pub mod materialize;
pub mod resolve;
pub mod typecheck;
pub mod welltyped;

pub use resolve::resolve;
pub use typecheck::typecheck;
