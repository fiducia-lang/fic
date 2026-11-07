//! The checks over the typed AST that no typing rule makes: information
//! flow between labelled regions and mappings, and the well-formedness the
//! Ccfg and the platform rely on.

pub mod infoflow;
mod sat;
pub mod wellformed;
pub mod welltyped;
