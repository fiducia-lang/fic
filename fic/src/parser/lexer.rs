//! Lexer primitives and keywords for the Fiducia language
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers.
//! Includes keywords, identifiers, numbers, comments, and whitespace handling.
use std::path::PathBuf;

use winnow::ascii::{multispace1, till_line_ending};
use winnow::combinator::{alt, delimited, preceded};
use winnow::error::{ContextError, ModalResult};
use winnow::prelude::*;
use winnow::token::{literal, take_until, take_while, take_till};

use super::datatypes::Address;

/// Result type alias for parser functions
pub type PResult<T> = ModalResult<T, ContextError>;

// ============================================================================
// Keywords
// ============================================================================

/// Keywords shared across Fiducia parsers
pub mod keyword {
    // Security labels
    pub const HIGH: &str = "High";
    pub const LOW: &str = "Low";

    // .fis keywords
    pub const MEMORY_REGION: &str = "MemoryRegion";
    pub const PROTECTION_DOMAIN: &str = "ProtectionDomain";
    pub const SYSTEM: &str = "System";
    pub const CHAN: &str = "Chan";

    // Channel labels
    pub const SYNC: &str = "Sync";
    pub const ASYNC: &str = "Async";
    //pub const BROADCAST: &str = "Broadcast";

    // .fi keywords
    pub const IMPORT: &str = "import";
    pub const AS: &str = "as";
    pub const MAPPING: &str = "Mapping";
    pub const IRQ: &str = "irq";  // a special channel, hardware interrupt request
    // pub const EXTERN: &str = "extern";
    pub const STRUCT: &str = "struct";
    pub const EVENTS: &str = "Events";
    pub const EVENT: &str = "Event";
    pub const PROCESS: &str = "Process";
    pub const SKIP: &str = "Skip";
    pub const OTHERWISE: &str = "otherwise";
    pub const INIT: &str = "init";
    pub const NOTIFIED: &str = "Notified()";

    // Boolean literals
    pub const BOOL: &str = "bool";
    pub const TRUE: &str = "true";
    pub const FALSE: &str = "false";

    // Integer literals
    pub const UINT: &str = "uint";
    pub const UINT8: &str = "uint8";
    pub const UINT16: &str = "uint16";
    pub const UINT32: &str = "uint32";
    pub const UINT64: &str = "uint64";
    pub const INT: &str = "int";
    pub const INT8: &str = "int8";
    pub const INT16: &str = "int16";
    pub const INT32: &str = "int32";
    pub const INT64: &str = "int64";

    // Pointer types
    pub const PTR: &str = "ptr";    
    pub const VOID: &str = "void";

    // Byte types
    pub const BYTE: &str = "byte"; 

}

// ============================================================================
// Symbol
// ============================================================================
pub mod symbol {
    // Pointers and References
    pub const STRUCT_FIELD_ACCESS: &str = ".";
    pub const ADDRESS_OF: &str = "&";
    pub const DEREFERENCE: &str = "*";
    
    // Process Algebra Operators
    //pub const ASSIGN: &str = "=";
    pub const CHANNEL_UNI: &str = "-->";
    pub const CHANNEL_BI: &str = "<->";
    pub const EVENT_PREFIX: &str = "->";
    pub const INTERLEAVE: &str = "|||";
    pub const PARALLEL: &str = "||";
    pub const SEQUENCIAL: &str = ";";
    pub const CHOICE: &str = "[ ]";
    pub const SEND: &str = "!";
    pub const RECEIVE: &str = "?";

    // Arithmetic Operators
    pub const PLUS: &str = "+";
    pub const MINUS: &str = "-";
    pub const MULTIPLY: &str = "*";
    pub const DIVIDE: &str = "/";
    pub const MODULO: &str = "%";

    // Logical Operators
    pub const EQUAL: &str = "==";
    pub const NOT_EQUAL: &str = "!=";
    pub const LESS_THAN: &str = "<";
    pub const LESS_EQUAL: &str = "<=";
    pub const GREATER_THAN: &str = ">";
    pub const GREATER_EQUAL: &str = ">=";
    pub const LOGICAL_AND: &str = "&&";
    pub const LOGICAL_OR: &str = "||";
    pub const LOGICAL_NOT: &str = "!";

    // Bitwise Operators
    pub const BITWISE_AND: &str = "&";
    pub const BITWISE_OR: &str = "|";
    pub const BITWISE_XOR: &str = "^";
    pub const LEFT_SHIFT: &str = "<<";
    pub const RIGHT_SHIFT: &str = ">>";
}

// ============================================================================
// Whitespace and Comments
// ============================================================================

/// Parse whitespace and comments
pub fn ws<'i>(input: &mut &'i str) -> PResult<()> {
    winnow::combinator::repeat(
        0..,
        alt((
            multispace1.void(),
            line_comment,
            block_comment,
        )),
    )
    .parse_next(input)
}

/// Parse a line comment: // ...
pub fn line_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("//", till_line_ending)
        .void()
        .parse_next(input)
}

/// Parse a block comment: /* ... */
pub fn block_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("/*", take_until(0.., "*/"), "*/")
        .void()
        .parse_next(input)
}

// ============================================================================
// Identifiers and Numbers
// ============================================================================

/// Parse an identifier: [a-zA-Z_][a-zA-Z0-9_]*
pub fn identifier<'i>(input: &mut &'i str) -> PResult<String> {
    (
        take_while(1, |c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
        .map(|s: &str| s.to_string())
        .parse_next(input)
}

/// Parse a hex number: 0x[0-9a-fA-F_]+
pub fn address<'i>(input: &mut &'i str) -> PResult<Address> {
    preceded(
        literal("0x"),
        take_while(1.., |c: char| c.is_ascii_hexdigit() || c == '_'),
    )
    .try_map(|s: &str| {
        let clean: String = s.chars().filter(|&c| c != '_').collect();
        u64::from_str_radix(&clean, 16).map(Address::from)
    })
    .parse_next(input)
}

/// Parse a string literal: "..."
pub fn string_literal<'i>(input: &mut &'i str) -> PResult<&'i str> {
    delimited(
        literal("\""),
        take_till(0.., '"'),
        literal("\""),
    )
    .parse_next(input)
}

// ============================================================================
// Keyword or symbol Utilities
// ===========================================================================
/// Parse a keyword literal
pub fn kw<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| {
        literal(s).parse_next(input)
    }
}

/// Parse a symbol literal
pub fn sym<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| literal(s).parse_next(input)
}

/// Parse a boolean literal (true/false)
pub fn bool_literal<'i>(input: &mut &'i str) -> PResult<bool> {
    alt((
        kw(keyword::TRUE).value(true),
        kw(keyword::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a file path
pub fn file_path<'i>(input: &mut &'i str) -> PResult<PathBuf> {
    (take_till(1.., '.'), ".", alt(("c", "rs"))).take().map(PathBuf::from)
        .parse_next(input)
}