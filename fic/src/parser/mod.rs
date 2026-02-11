//! Parser module for the Fiducia language
//!
//! This module provides parsers for Fiducia language files:
//! - `.fis` files: System description (memory regions, protection domains, channels)
//! - `.fi` files: Program implementation (imports, mappings, IRQs)
//!
//! # Module Organization
//!
//! - `ast`: Abstract Syntax Tree type definitions
//! - `lexer`: Shared lexer primitives (keywords, tokens, identifiers, comments)
//! - `system`: Grammar rules for .fis files
//! - `program`: Grammar rules for .fi files

pub mod error;
pub mod ast;
pub mod datatypes;
pub mod infoflow;
pub mod lexer;
pub mod system;
pub mod program;

// Re-export commonly used types
pub use ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, System, ProtectionDomainDecl,
    SystemDecl, Program, Import, MappingDecl, Project, PdProgram,
};
// Re-export data types
pub use datatypes::{Address, PageSize, Permission};
// Re-export SecurityLabel type
pub use infoflow::SecurityLabel;
// Re-export error types
pub use error::ParseError;
// Re-export parse functions
pub use system::parse;
pub use program::parse as parse_program;
