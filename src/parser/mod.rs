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
//! - [`channel`]: Channel declaration parser (`Chan`, `Sync Chan`, `Async Chan`)
//! - [`expr`]: Expression language stubs
//! - [`infoflow`]: Security label types for information flow control
//! - [`lexer`]: Shared lexer primitives (keywords, tokens, identifiers, comments)
//! - [`program`]: Grammar rules for `.fi` files
//! - [`system`]: Grammar rules for `.fis` files
//! - [`types`]: Core types (addresses, page sizes, permissions, language types)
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

pub use crate::error::{format_errors, Diagnostic, Diagnostics};
pub use ast::{
    ChannelDecl, ChannelKind, Declaration, Fiducia, Import, MappingDecl, MemoryRegionDecl,
    PdProgram, Program, ProtectionDomainDecl, System, SystemDecl,
};
pub use channel::parse as parse_channel;
pub use infoflow::SecurityLabel;
pub use lexer::{identifier, keyword, offset_of, reserved, symbol, ws, PResult};
pub use program::parse as parse_program;
pub use system::parse as parse_system;
pub use types::parse as parse_types;
pub use types::{Address, PageSize, Permission};
