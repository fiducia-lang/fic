//! Lexer primitives and keywords for the Fiducia language
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers.
//! Includes keywords, identifiers, numbers, comments, and whitespace handling.

use std::path::PathBuf;

use winnow::ascii::{multispace1, till_line_ending};
use winnow::combinator::{alt, delimited, preceded, repeat};
use winnow::error::{ContextError, ModalResult, StrContext, StrContextValue};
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

    // .fi keywords
    pub const IMPORT: &str = "import";
    pub const AS: &str = "as";
    pub const MAPPING: &str = "Mapping";
    pub const IRQ: &str = "irq";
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
// Symbols
// ============================================================================

pub mod symbol {
    // Pointers and References
    pub const STRUCT_FIELD_ACCESS: &str = ".";
    pub const ADDRESS_OF: &str = "&";
    pub const DEREFERENCE: &str = "*";

    // Process Algebra Operators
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

/// Parse whitespace and comments (zero or more)
pub fn ws<'i>(input: &mut &'i str) -> PResult<()> {
    repeat(0.., alt((
        multispace1.void(),
        line_comment,
        block_comment,
    )))
    .parse_next(input)
}

/// Parse a line comment: // ...
fn line_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("//", till_line_ending).void().parse_next(input)
}

/// Parse a block comment: /* ... */
fn block_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("/*", take_until(0.., "*/"), "*/").void().parse_next(input)
}

// ============================================================================
// Identifiers and Literals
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

/// Parse a hex address: 0x[0-9a-fA-F_]+
pub fn address<'i>(input: &mut &'i str) -> PResult<Address> {
    preceded("0x", take_while(1.., |c: char| c.is_ascii_hexdigit() || c == '_'))
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            u64::from_str_radix(&clean, 16).map(Address::from)
        })
        .context(StrContext::Label("hex address"))
        .context(StrContext::Expected(StrContextValue::Description("0x followed by hex digits")))
        .parse_next(input)
}

/// Parse a decimal integer with optional underscores: [0-9][0-9_]*
pub fn decimal<'i, T>(input: &mut &'i str) -> PResult<T>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display + std::fmt::Debug + std::error::Error + Send + Sync + 'static,
{
    take_while(1.., |c: char| c.is_ascii_digit() || c == '_')
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            clean.parse::<T>()
        })
        .context(StrContext::Label("decimal integer"))
        .parse_next(input)
}

/// Parse a string literal: "..."
pub fn string_literal<'i>(input: &mut &'i str) -> PResult<&'i str> {
    delimited('"', take_till(0.., '"'), '"').parse_next(input)
}

/// Parse a boolean literal (true/false)
pub fn bool_literal<'i>(input: &mut &'i str) -> PResult<bool> {
    alt((
        reserved(keyword::TRUE).value(true),
        reserved(keyword::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a file path: name.ext where ext is "c" or "rs"
pub fn file_path<'i>(input: &mut &'i str) -> PResult<PathBuf> {
    (take_till(1.., '.'), ".", alt(("c", "rs")))
        .take()
        .map(PathBuf::from)
        .parse_next(input)
}

// ============================================================================
// Keyword and Symbol Utilities
// ============================================================================

/// Parse a reserved token (keyword or symbol)
pub fn reserved<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| literal(s).parse_next(input)
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // --- Whitespace and Comments ---

    #[test]
    fn test_ws_empty() {
        let mut input = "hello";
        ws(&mut input).unwrap();
        assert_eq!(input, "hello");
    }

    #[test]
    fn test_ws_spaces_and_newlines() {
        let mut input = "  \n\t rest";
        ws(&mut input).unwrap();
        assert_eq!(input, "rest");
    }

    #[test]
    fn test_ws_line_comment() {
        let mut input = "// comment\nrest";
        ws(&mut input).unwrap();
        assert_eq!(input, "rest");
    }

    #[test]
    fn test_ws_block_comment() {
        let mut input = "/* block */rest";
        ws(&mut input).unwrap();
        assert_eq!(input, "rest");
    }

    #[test]
    fn test_ws_mixed() {
        let mut input = "  // line\n  /* block */ \n rest";
        ws(&mut input).unwrap();
        assert_eq!(input, "rest");
    }

    // --- Identifiers ---

    #[test]
    fn test_identifier_simple() {
        let mut input = "foo rest";
        assert_eq!(identifier(&mut input).unwrap(), "foo");
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_identifier_with_underscores() {
        let mut input = "ring_buffer_1";
        assert_eq!(identifier(&mut input).unwrap(), "ring_buffer_1");
    }

    #[test]
    fn test_identifier_leading_underscore() {
        let mut input = "_private";
        assert_eq!(identifier(&mut input).unwrap(), "_private");
    }

    #[test]
    fn test_identifier_rejects_leading_digit() {
        let mut input = "123abc";
        assert!(identifier(&mut input).is_err());
    }

    // --- Address ---

    #[test]
    fn test_address_basic() {
        let mut input = "0x1000";
        assert_eq!(address(&mut input).unwrap(), Address::new(0x1000));
    }

    #[test]
    fn test_address_with_underscores() {
        let mut input = "0xFE00_0000";
        assert_eq!(address(&mut input).unwrap(), Address::new(0xFE00_0000));
    }

    #[test]
    fn test_address_uppercase_hex() {
        let mut input = "0xDEAD_BEEF";
        assert_eq!(address(&mut input).unwrap(), Address::new(0xDEAD_BEEF));
    }

    #[test]
    fn test_address_rejects_decimal() {
        let mut input = "1000";
        assert!(address(&mut input).is_err());
    }

    // --- String Literal ---

    #[test]
    fn test_string_literal_basic() {
        let mut input = r#""rw" rest"#;
        assert_eq!(string_literal(&mut input).unwrap(), "rw");
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_string_literal_empty() {
        let mut input = r#""""#;
        assert_eq!(string_literal(&mut input).unwrap(), "");
    }

    // --- Bool Literal ---

    #[test]
    fn test_bool_true() {
        let mut input = "true";
        assert_eq!(bool_literal(&mut input).unwrap(), true);
    }

    #[test]
    fn test_bool_false() {
        let mut input = "false";
        assert_eq!(bool_literal(&mut input).unwrap(), false);
    }

    #[test]
    fn test_bool_rejects_other() {
        let mut input = "yes";
        assert!(bool_literal(&mut input).is_err());
    }

    // --- File Path ---

    #[test]
    fn test_file_path_c() {
        let mut input = "eth.c";
        assert_eq!(file_path(&mut input).unwrap(), PathBuf::from("eth.c"));
    }

    #[test]
    fn test_file_path_rs() {
        let mut input = "driver.rs";
        assert_eq!(file_path(&mut input).unwrap(), PathBuf::from("driver.rs"));
    }

    #[test]
    fn test_file_path_rejects_other_ext() {
        let mut input = "foo.py";
        assert!(file_path(&mut input).is_err());
    }

    // --- Reserved ---

    #[test]
    fn test_reserved_keyword() {
        let mut input = "Mapping rest";
        assert_eq!(reserved(keyword::MAPPING).parse_next(&mut input).unwrap(), "Mapping");
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_reserved_symbol() {
        let mut input = "<-> rest";
        assert_eq!(reserved(symbol::CHANNEL_BI).parse_next(&mut input).unwrap(), "<->");
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_reserved_mismatch() {
        let mut input = "Chan";
        assert!(reserved(keyword::SYSTEM).parse_next(&mut input).is_err());
    }
}
