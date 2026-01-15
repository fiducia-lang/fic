//! Lexer primitives and keywords for the Fiducia language
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers.
//! Includes keywords, identifiers, numbers, comments, and whitespace handling.

use winnow::combinator::{alt, delimited, preceded};
use winnow::error::{ContextError, ErrMode, ModalResult};
use winnow::prelude::*;
use winnow::token::{literal, take_till, take_while};

use crate::sdf::SecurityLabel;

/// Result type alias for parser functions
pub type PResult<T> = ModalResult<T, ContextError>;

// ============================================================================
// Keywords
// ============================================================================

/// Keywords shared across Fiducia parsers
pub mod keywords {
    // Shared keywords
    pub const HIGH: &str = "High";
    pub const LOW: &str = "Low";

    // .fis keywords
    pub const MEMORY_REGION: &str = "MemoryRegion";
    pub const PROTECTION_DOMAIN: &str = "ProtectionDomain";
    pub const SYSTEM: &str = "System";
    pub const CHAN: &str = "Chan";
    pub const SYNC: &str = "Sync";
    pub const ASYNC: &str = "Async";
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

// ============================================================================
// Keyword and Symbol Utilities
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

/// Parse a symbol with surrounding whitespace
pub fn sym<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, literal(s), ws).parse_next(input)
}

/// Parse a keyword with surrounding whitespace
pub fn kw<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, keyword(s), ws).parse_next(input)
}

// ============================================================================
// Security Labels
// ============================================================================

/// Parse a security label (High or Low)
pub fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        keyword(keywords::HIGH).value(SecurityLabel::High),
        keyword(keywords::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}
