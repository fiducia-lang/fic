//! Compilation passes: analysis and checking over the parsed AST.
pub mod data;
pub mod layout;
pub mod resolve;
pub mod typecheck;
pub mod welltyped;

pub use resolve::resolve as resolve;
pub use typecheck::typecheck as typecheck;