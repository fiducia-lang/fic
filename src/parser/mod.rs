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
//! - [`statement`]: Statement grammar (variable declarations, assignments, calls)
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
//! assert_eq!(system.protection_domains.len(), 1);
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
pub mod lexer;

pub mod expr;
pub mod infoflow;
pub mod statement;
pub mod types;

pub mod channel;
pub mod data;
pub mod event;
pub mod process;
pub mod program;
pub mod system;

pub use crate::error::{format_errors, Diagnostic, Diagnostics};
pub use ast::{
    ChannelBuffer, ChannelDecl, ChannelKind, Fiducia, Import, MappingDecl, MemoryRegionDecl,
    PdProgram, Program, ProtectionDomainDecl, System, SystemDecl,
};
pub use lexer::{identifier, keyword, offset_of, reserved, symbol, ws, PResult};

pub use expr::parse as parse_expr;
pub use infoflow::{security_label, SecurityLabel};
pub use statement::parse as parse_statement;
pub use types::parse as parse_types;
pub use types::typed_param;
pub use types::{Address, PageSize, Permission};

pub use channel::parse as parse_channel;
pub use data::parse as parse_data;
pub use event::parse as parse_event;
pub use event::parse_event_decl;
pub use process::parse as parse_process;
pub use program::parse as parse_program;
pub use system::parse as parse_system;
