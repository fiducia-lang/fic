//! Parser module for the Fiducia language
//!
//! This module provides parsers for Fiducia language files:
//! - `.fis` files: System description (memory regions, protection domains, channels)
//! - `.fi` files: Program implementation (imports, mappings, IRQs)
//!
//! # Module Organization
//!
//! - [`allocator`]: Virtual address and channel ID allocation
//! - [`ast`]: Abstract Syntax Tree type definitions
//! - [`datatypes`]: Core types (addresses, page sizes, permissions)
//! - [`infoflow`]: Security label types for information flow control
//! - [`lexer`]: Shared lexer primitives (keywords, tokens, identifiers, comments)
//! - [`system`]: Grammar rules for `.fis` files
//! - [`program`]: Grammar rules for `.fi` files
//! - [`error`]: Parse error diagnostics with source-annotated rendering
//! - [`validate`]: Cross-reference and semantic validation
//!
//! # Examples
//!
//! Parse a system description (`.fis`):
//!
//! ```
//! let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
//! assert_eq!(system.declarations.len(), 1);
//! ```
//!
//! Parse a program implementation (`.fi`):
//!
//! ```
//! let program = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
//! assert_eq!(program.imports.len(), 1);
//! ```

pub mod allocator;
pub mod ast;
pub mod datatypes;
pub mod error;
pub mod infoflow;
pub mod lexer;
pub mod program;
pub mod system;
pub mod validate;

// Re-export commonly used types
pub use ast::{
    ChannelDecl, ChannelKind, Declaration, Import, MappingDecl, MemoryRegionDecl, PdProgram,
    Program, Project, ProtectionDomainDecl, System, SystemDecl,
};
// Re-export data types
pub use datatypes::{Address, PageSize, Permission};
// Re-export SecurityLabel type
pub use infoflow::SecurityLabel;
// Re-export error types
pub use error::ParseError;
// Re-export parse functions
pub use program::parse as parse_program;
pub use system::parse as parse_system;
