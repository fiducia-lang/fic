//! Lexer primitives and keywords for the Fiducia language
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers.
//! Includes keywords, identifiers, numbers, comments, and whitespace handling.

use std::result;

use winnow::combinator::{alt, delimited, preceded};
use winnow::error::{ContextError, ErrMode, ModalResult};
use winnow::prelude::*;
use winnow::token::{literal, take_till, take_while};

use super::infoflow::SecurityLabel;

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
    pub const IRQ: &str = "irq"; // TODO: declare it with Protection domain?
    // pub const EXTERN: &str = "extern";
    pub const STRUCT: &str = "struct";
    pub const EVENTS: &str = "Events";
    pub const EVENT: &str = "Event";
    pub const PROCESS: &str = "Process";
    pub const SKIP: &str = "Skip";
    pub const OTHERWISE: &str = "otherwise";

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
    pub const ASSIGN: &str = "=";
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

    // Parentheses and Brackets
    pub const LPAREN: &str = "(";
    pub const RPAREN: &str = ")";
    pub const LBRACE: &str = "{";
    pub const RBRACE: &str = "}";
    pub const LBRACKET: &str = "[";
    pub const RBRACKET: &str = "]";

    // Others
    pub const COMMA: &str = ",";
    pub const SEMICOLON: &str = ";";
}

// ============================================================================
// Whitespace and Comments
// ============================================================================

/// Parse whitespace and comments
pub fn ws<'i>(input: &mut &'i str) -> PResult<()> {
    winnow::combinator::repeat(
        0..,
        alt((
            take_while(1.., |c: char| c.is_ascii_whitespace()).void(),
            line_comment.void(),
            block_comment.void(),
        )),
    )
    .parse_next(input)
}

/// Parse a line comment: // ...
pub fn line_comment<'i>(input: &mut &'i str) -> PResult<&'i str> {
    (literal("//"), take_till(0.., |c| c == '\n' || c == '\r'))
        .take()
        .parse_next(input)
}

/// Parse a block comment: /* ... */
pub fn block_comment<'i>(input: &mut &'i str) -> PResult<&'i str> {
    let start = *input;
    if !input.starts_with("/*") {
        return Err(ErrMode::Backtrack(ContextError::new()));
    }
    *input = &input[2..];
    if let Some(end) = input.find("*/") {
        let result = &start[..end + 4];
        *input = &input[end + 2..];
        Ok(result)
    } else {
        Err(ErrMode::Backtrack(ContextError::new()))
    }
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

/// Parse a decimal number: [0-9][0-9_]*
pub fn number<'i>(input: &mut &'i str) -> PResult<u64> {
    take_while(1.., |c: char| c.is_ascii_digit() || c == '_')
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            clean.parse::<u64>()
        })
        .parse_next(input)
}

/// Parse a hex number: 0x[0-9a-fA-F_]+
pub fn hex_number<'i>(input: &mut &'i str) -> PResult<u64> {
    preceded(
        literal("0x"),
        take_while(1.., |c: char| c.is_ascii_hexdigit() || c == '_'),
    )
    .try_map(|s: &str| {
        let clean: String = s.chars().filter(|&c| c != '_').collect();
        u64::from_str_radix(&clean, 16)
    })
    .parse_next(input)
}

/// Parse a string literal: "..."
pub fn string_literal<'i>(input: &mut &'i str) -> PResult<String> {
    delimited(
        literal("\""),
        take_while(0.., |c: char| c != '"' && c != '\n'),
        literal("\""),
    )
    .map(|s: &str| s.to_string())
    .parse_next(input)
}

// ============================================================================
// Keyword or symbol Utilities
// ============================================================================

/// Parse a keyword, ensuring it's not followed by alphanumeric chars
pub fn keyword<'i>(kw: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| {
        let result = literal(kw).parse_next(input)?;
        // Ensure not followed by alphanumeric or underscore
        if let Some(c) = input.chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                return Err(ErrMode::Backtrack(ContextError::new()));
            }
        }
        Ok(result)
    }
}

/// Parse a keyword with surrounding whitespace
pub fn kw<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, keyword(s), ws).parse_next(input)
}

// ============================================================================
// Symbol Utilities
// ============================================================================
pub fn symbol<'i>(sym: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| {
        let result = literal(sym).parse_next(input)?;
        // Ensure not followed by alphanumeric or underscore
        if let Some(c) = input.chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                return Err(ErrMode::Backtrack(ContextError::new()));
            }
        }
        Ok(result)
    }
}

/// Parse a symbol with surrounding whitespace
pub fn sym<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, symbol(s), ws).parse_next(input)
}

// ============================================================================
// Security Labels
// ============================================================================

/// Parse a security label (High or Low)
pub fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        keyword(keyword::HIGH).value(SecurityLabel::High),
        keyword(keyword::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}