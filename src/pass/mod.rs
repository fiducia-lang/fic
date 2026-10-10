//! Compilation passes: analysis and checking over the parsed AST.
pub mod const_eval;
pub mod infoflow;
pub mod layout;
pub mod resolve;
pub mod symtab;
pub mod tyctx;
pub mod welltyped;

pub use infoflow::infoflow;
pub use resolve::resolve;
