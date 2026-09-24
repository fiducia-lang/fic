//! Compilation passes: analysis and checking over the parsed AST.
pub mod const_eval;
pub mod materialize;
pub mod resolve;
pub mod symtab;
pub mod tyctx;
pub mod typecheck;
pub mod welltyped;

pub use resolve::resolve;
pub use typecheck::typecheck;
