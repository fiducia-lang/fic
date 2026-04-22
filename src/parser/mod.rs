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
//! - [`crate::error`]: Compiler diagnostics with source-annotated rendering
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
pub mod channel;
pub mod expr;
pub mod infoflow;
pub mod lexer;
pub mod program;
pub mod system;
pub mod types;

// Re-export commonly used types
pub use ast::{
    ChannelDecl, ChannelKind, Declaration, Fiducia, Import, MappingDecl, MemoryRegionDecl,
    PdProgram, Program, ProtectionDomainDecl, System, SystemDecl,
};
// Re-export lexer utility parsers
pub use lexer::{identifier, keyword, offset_of, reserved, symbol, ws, PResult};
// Re-export channel parser
pub use channel::parse as parse_channel;
// Re-export types parser
pub use types::parse as parse_types;
// Re-export data types
pub use types::{Address, PageSize, Permission};
// Re-export SecurityLabel type
pub use infoflow::SecurityLabel;
// Re-export error types (from crate::error)
pub use crate::error::{format_errors, Diagnostic, Diagnostics};
// Re-export parse functions
pub use program::parse as parse_program;
pub use system::parse as parse_system;
