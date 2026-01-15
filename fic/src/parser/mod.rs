//! Parser module for the Fiducia language
//!
//! This module provides parsers for Fiducia language files:
//! - `.fis` files: System description (memory regions, protection domains, channels)
//! - `.fi` files: Program implementation (to be implemented)
//!
//! # Module Organization
//!
//! - `ast`: Abstract Syntax Tree type definitions
//! - `lexer`: Shared lexer primitives (keywords, tokens, identifiers, comments)
//! - `parser_fis`: Grammar rules for .fis files

pub mod ast;
pub mod types;
pub mod infoflow;
pub mod lexer;
pub mod system;

// Re-export commonly used types
pub use ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, System, ProtectionDomainDecl,
    SystemDecl, Program,
};
// Re-export SecurityLabel type
pub use infoflow::SecurityLabel;
// Re-export parse functions
pub use system::parse;
