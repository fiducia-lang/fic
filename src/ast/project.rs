//! The project AST node: the `.fis` and its programs, as the front end
//! binds them.

use serde::Serialize;

use super::program::Program;
use super::system::System;

/// A parsed project: the `.fis` system description and its programs, one
/// per protection domain.
///
/// Produced by [`crate::frontend::parse_sources`], which binds each PD to
/// its `.fi` (`eth_outer.fi` implements the PD `eth_outer`).
#[derive(Debug, Clone, Serialize)]
pub struct Fiducia {
    /// The system description AST.
    pub system: System,
    /// Each protection domain's program, `programs[i]` implementing
    /// `system.protection_domains[i]`.
    pub programs: Vec<Program>,
}
