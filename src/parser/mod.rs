//! Parser module for the Fiducia language
//!
//! This module provides parsers for Fiducia language files:
//! - `.fis` files: System description (memory regions, protection domains, channels)
//! - `.fi` files: Program implementation (imports, mappings, IRQs)
//!
//! # Module Organization
//!
//! - [`allocator`]: Virtual address and channel ID allocation
//! - `data`: Data-layer grammar (struct/const declarations), shared by the
//!   `.fis` and `.fi` surfaces
//! - [`expr`]: Expression grammar
//! - [`lexer`]: Shared lexer primitives (keywords, tokens, identifiers, comments)
//! - [`program`]: Grammar rules for `.fi` files
//! - [`statement`]: Statement grammar (variable declarations, assignments, calls)
//! - [`system`]: Grammar rules for `.fis` files, including channel and data-layer
//!   (struct/const) declarations — all top-level `.fis` items
//! - [`types`]: Type expression grammar and information flow security label keywords
//! - [`tokenize`]: Standalone lexical scan (keywords/operators/literals) for
//!   editor semantic highlighting — reuses [`lexer`]'s tables, not the AST
//! - [`crate::ast`]: AST node type definitions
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

pub mod lexer;

pub mod expr;
pub mod statement;
pub mod types;

mod data;
mod recovery;

pub mod event;
pub mod process;
pub mod program;
pub mod system;
pub mod tokenize;

pub use crate::error::{format_errors, Diagnostic, Diagnostics};
pub use lexer::{identifier, keyword, offset_of, reserved, symbol, ws, PResult};
pub use tokenize::{tokenize, Token, TokenKind};

pub use expr::parse as parse_expr;
pub use statement::parse as parse_statement;
pub use types::parse as parse_types;
pub use types::security_label;
pub use types::typed_param;

pub use event::parse as parse_event;
pub use event::parse_evt_decl;
pub use process::parse as parse_process;
pub use program::parse as parse_program;
pub use system::parse as parse_system;
