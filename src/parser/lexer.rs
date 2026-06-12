//! Lexer primitives and keywords for the Fiducia language.
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers:
//! keywords, identifiers, numeric/string/boolean literals, file paths,
//! whitespace, and comment handling.

use std::error::Error;
use std::fmt::{Debug, Display};
use std::path::PathBuf;
use std::str::FromStr;

use winnow::ascii::{multispace1, till_line_ending};
use winnow::combinator::{alt, delimited, not, opt, preceded, repeat, terminated};
use winnow::error::{ContextError, ModalResult, StrContext, StrContextValue};
use winnow::prelude::*;
use winnow::token::{literal, one_of, take_till, take_until, take_while};

/// Result type alias for parser functions.
///
/// Wraps winnow's `ModalResult` with `ContextError` for rich diagnostics.
pub type PResult<T> = ModalResult<T, ContextError>;

// ============================================================================
// Keywords
// ============================================================================

/// Reserved keyword constants shared across Fiducia parsers.
pub mod keyword {
    // Security labels
    /// `High` security label.
    pub const HIGH: &str = "High";
    /// `Low` security label.
    pub const LOW: &str = "Low";

    // .fis keywords
    /// Memory region declaration keyword.
    pub const MEMORY_REGION: &str = "MemoryRegion";
    /// Protection domain declaration keyword.
    pub const PROTECTION_DOMAIN: &str = "ProtectionDomain";
    /// System composition keyword.
    pub const SYSTEM: &str = "System";
    /// Channel declaration keyword.
    pub const CHAN: &str = "Chan";

    // Channel labels
    /// Synchronous channel modifier.
    pub const SYNC: &str = "Sync";
    /// Asynchronous channel modifier.
    pub const ASYNC: &str = "Async";
    /// the via keyword for async channels buffers
    pub const VIA: &str = "via";

    // .fi keywords
    /// Import declaration keyword.
    pub const IMPORT: &str = "import";
    /// Import alias keyword.
    pub const AS: &str = "as";
    /// Mapping declaration keyword.
    pub const MAPPING: &str = "Mapping";
    /// IRQ keyword.
    pub const IRQ: &str = "irq";
    /// Struct definition keyword.
    pub const STRUCT: &str = "struct";
    /// Flat event declaration keyword (`evt name: body`).
    pub const EVT: &str = "evt";
    /// Flat process definition keyword (`proc Name() { body }`).
    pub const PROC: &str = "proc";
    /// Skip (deadlock-free termination) keyword.
    pub const SKIP: &str = "Skip";
    /// Divergence (self loop) keyword, replacing `Omega` (Ω) from `CoreFi` paper.
    pub const DIV: &str = "Div";
    /// Otherwise guard keyword.
    pub const DEFAULT: &str = "default";

    // Boolean literals
    /// Boolean type keyword.
    pub const BOOL: &str = "bool";
    /// Boolean `true` literal.
    pub const TRUE: &str = "true";
    /// Boolean `false` literal.
    pub const FALSE: &str = "false";

    // Integer type keywords
    /// Arbitrary-precision unsigned integer type.
    pub const UINT: &str = "uint";
    /// 8-bit unsigned integer type.
    pub const UINT8: &str = "uint8";
    /// 16-bit unsigned integer type.
    pub const UINT16: &str = "uint16";
    /// 32-bit unsigned integer type.
    pub const UINT32: &str = "uint32";
    /// 64-bit unsigned integer type.
    pub const UINT64: &str = "uint64";
    /// Arbitrary-precision signed integer type.
    pub const INT: &str = "int";
    /// 8-bit signed integer type.
    pub const INT8: &str = "int8";
    /// 16-bit signed integer type.
    pub const INT16: &str = "int16";
    /// 32-bit signed integer type.
    pub const INT32: &str = "int32";
    /// 64-bit signed integer type.
    pub const INT64: &str = "int64";

    // Pointer types (removed — Fiducia has no pointer types)
    /// Void type keyword.
    pub const VOID: &str = "void";

    // Scalar types
    /// Byte type keyword.
    pub const BYTE: &str = "byte";
    /// Address type keyword (platform-width virtual/physical address).
    pub const ADDRESS: &str = "Address";
}

// ============================================================================
// Symbols
// ============================================================================

/// Operator and punctuation symbol constants.
pub mod symbol {
    // Pointers and References
    /// Struct field access: `.`
    pub const STRUCT_FIELD_ACCESS: &str = ".";
    /// Address-of operator: `&`
    pub const ADDRESS_OF: &str = "&";
    /// Dereference operator: `*`
    pub const DEREFERENCE: &str = "*";

    // Process Algebra Operators
    /// Unidirectional channel: `-->`
    pub const CHANNEL_UNI: &str = "-->";
    /// Bidirectional channel: `<->`
    pub const CHANNEL_BI: &str = "<->";
    /// Event prefix: `->`
    pub const EVENT_PREFIX: &str = "->";
    /// Interleave (parallel) operator: `|||`
    pub const INTERLEAVE: &str = "|||";
    /// Parallel composition: `||`
    pub const PARALLEL: &str = "||";
    /// Sequential composition: `;`. Used as a separator between
    /// process expressions inside a body. The bare literal `;` is
    /// reserved for terminating a process declaration; reference this
    /// constant via `symbol::SEQUENTIAL` so the two roles read
    /// distinctly at call sites.
    pub const SEQUENTIAL: &str = ";";
    /// External choice: `[ ]`
    pub const CHOICE: &str = "[ ]";
    /// Channel send: `!`
    pub const SEND: &str = "!";
    /// Channel receive: `?`
    pub const RECEIVE: &str = "?";

    // Arithmetic Operators
    /// Addition: `+`
    pub const PLUS: &str = "+";
    /// Subtraction: `-`
    pub const MINUS: &str = "-";
    /// Multiplication: `*`
    pub const MULTIPLY: &str = "*";
    /// Division: `/`
    pub const DIVIDE: &str = "/";
    /// Modulo: `%`
    pub const MODULO: &str = "%";

    // Logical Operators
    /// Equality: `==`
    pub const EQUAL: &str = "==";
    /// Inequality: `!=`
    pub const NOT_EQUAL: &str = "!=";
    /// Less than: `<`
    pub const LESS_THAN: &str = "<";
    /// Less than or equal: `<=`
    pub const LESS_EQUAL: &str = "<=";
    /// Greater than: `>`
    pub const GREATER_THAN: &str = ">";
    /// Greater than or equal: `>=`
    pub const GREATER_EQUAL: &str = ">=";
    /// Logical AND: `&&`
    pub const LOGICAL_AND: &str = "&&";
    /// Logical OR: `||`
    pub const LOGICAL_OR: &str = "||";
    /// Logical NOT: `!`
    pub const LOGICAL_NOT: &str = "!";

    // Bitwise Operators
    /// Bitwise AND: `&`
    pub const BITWISE_AND: &str = "&";
    /// Bitwise OR: `|`
    pub const BITWISE_OR: &str = "|";
    /// Bitwise XOR: `^`
    pub const BITWISE_XOR: &str = "^";
    /// Left shift: `<<`
    pub const LEFT_SHIFT: &str = "<<";
    /// Right shift: `>>`
    pub const RIGHT_SHIFT: &str = ">>";
}

// ============================================================================
// Whitespace and Comments
// ============================================================================

/// Skip whitespace and comments (zero or more).
///
/// Handles spaces, tabs, newlines, `// line` comments, and `/* block */` comments.
pub fn ws<'i>(input: &mut &'i str) -> PResult<()> {
    repeat(0.., alt((multispace1.void(), line_comment, block_comment))).parse_next(input)
}

/// Parse a line comment: `// ...`
fn line_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("//", till_line_ending).void().parse_next(input)
}

/// Parse a block comment: `/* ... */`
fn block_comment<'i>(input: &mut &'i str) -> PResult<()> {
    ("/*", take_until(0.., "*/"), "*/").void().parse_next(input)
}

// ============================================================================
// Identifiers and Literals
// ============================================================================

/// Parse an identifier: `[a-zA-Z_][a-zA-Z0-9_]*`.
pub fn identifier<'i>(input: &mut &'i str) -> PResult<String> {
    (
        take_while(1, |c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
        .map(|s: &str| s.to_string())
        .parse_next(input)
}

/// Parse a hex literal: `0x[0-9a-fA-F][0-9a-fA-F_]*`.
///
/// Underscores are allowed as visual separators (e.g., `0xFE00_0000`).
pub fn hex<'i>(input: &mut &'i str) -> PResult<u64> {
    preceded(
        "0x",
        (
            one_of(|c: char| c.is_ascii_hexdigit()),
            take_while(0.., |c: char| c.is_ascii_hexdigit() || c == '_'),
        )
            .take(),
    )
    .try_map(|s: &str| {
        let clean: String = s.chars().filter(|&c| c != '_').collect();
        u64::from_str_radix(&clean, 16)
    })
    .context(StrContext::Label("hex literal"))
    .context(StrContext::Expected(StrContextValue::Description(
        "0x followed by hex digits",
    )))
    .parse_next(input)
}

/// Parse an unsigned decimal literal with underscores: `[0-9][0-9_]*`.
/// Generic over the output type `T`. Use this in positions where a sign
/// is handled separately (e.g. expression literals, where `-` is the
/// unary negation operator).
pub fn decimal<'i, T>(input: &mut &'i str) -> PResult<T>
where
    T: FromStr,
    T::Err: Display + Debug + Error + Send + Sync + 'static,
{
    (
        one_of(|c: char| c.is_ascii_digit()),
        take_while(0.., |c: char| c.is_ascii_digit() || c == '_'),
    )
        .take()
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            clean.parse::<T>()
        })
        .context(StrContext::Label("decimal literal"))
        .parse_next(input)
}

/// Parse a integer literal with optional sign and underscores: `-?[0-9][0-9_]*`.
/// Generic over the output type `T` (e.g., `i8`, `i16`, `i32`, `u8`, `u16`, `u32`).
pub fn integer_literal<'i, T>(input: &mut &'i str) -> PResult<T>
where
    T: FromStr,
    T::Err: Display + Debug + Error + Send + Sync + 'static,
{
    (
        opt('-'),
        one_of(|c: char| c.is_ascii_digit()),
        take_while(0.., |c: char| c.is_ascii_digit() || c == '_'),
    )
        .take()
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            clean.parse::<T>()
        })
        .context(StrContext::Label("integer literal"))
        .parse_next(input)
}
/// Parse a double-quoted string literal: `"..."`.
pub fn string_literal<'i>(input: &mut &'i str) -> PResult<&'i str> {
    delimited('"', take_till(0.., '"'), '"').parse_next(input)
}

/// Parse a boolean literal (`true` or `false`).
pub fn bool_literal<'i>(input: &mut &'i str) -> PResult<bool> {
    alt((
        reserved(keyword::TRUE).value(true),
        reserved(keyword::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a file path: `name.ext` where ext is `c` or `rs`.
pub fn file_path<'i>(input: &mut &'i str) -> PResult<PathBuf> {
    (take_till(1.., '.'), ".", alt(("c", "rs")))
        .take()
        .map(PathBuf::from)
        .parse_next(input)
}

// ============================================================================
// Keyword and Symbol Utilities
// ============================================================================

/// Parse a reserved token (keyword or symbol) as an exact literal match.
pub fn reserved<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| {
        terminated(
            literal(s),
            not(one_of(|c: char| c.is_ascii_alphanumeric() || c == '_')),
        )
        .parse_next(input)
    }
}

/// Zero-consuming parser that returns the current byte offset relative to `full_input`.
pub fn offset_of<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<usize> + 'i {
    move |input: &mut &'i str| Ok(full_input.len() - input.len())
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

    // --- Integer Literals ---
    #[test]
    fn test_integer_literal_basic() {
        let mut input = "42 rest";
        assert_eq!(integer_literal::<u8>(&mut input).unwrap(), 42);
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_integer_literal_negative() {
        let mut input = "-42 rest";
        assert_eq!(integer_literal::<i8>(&mut input).unwrap(), -42);
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_integer_literal_with_underscores() {
        let mut input = "1_000_000 rest";
        assert_eq!(integer_literal::<u32>(&mut input).unwrap(), 1_000_000);
        assert_eq!(input, " rest");
    }
    #[test]
    fn test_integer_literal_rejects_non_digits() {
        let mut input = "abc";
        assert!(integer_literal::<u32>(&mut input).is_err());
    }

    #[test]
    fn test_integer_literal_rejects_leading_underscore() {
        let mut input = "_1000";
        assert!(integer_literal::<u32>(&mut input).is_err());
    }

    // --- Hex ---

    #[test]
    fn test_hex_basic() {
        let mut input = "0x1000";
        assert_eq!(hex(&mut input).unwrap(), 0x1000);
    }

    #[test]
    fn test_hex_rejects_starting_underscore() {
        let mut input = "0x_1000";
        assert!(hex(&mut input).is_err());
    }

    #[test]
    fn test_hex_with_underscores() {
        let mut input = "0xFE00_0000";
        assert_eq!(hex(&mut input).unwrap(), 0xFE00_0000);
    }

    #[test]
    fn test_hex_uppercase() {
        let mut input = "0xDEAD_BEEF";
        assert_eq!(hex(&mut input).unwrap(), 0xDEAD_BEEF);
    }

    #[test]
    fn test_hex_rejects_decimal() {
        let mut input = "1000";
        assert!(hex(&mut input).is_err());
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
        assert_eq!(
            reserved(keyword::MAPPING).parse_next(&mut input).unwrap(),
            "Mapping"
        );
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_reserved_symbol() {
        let mut input = "<-> rest";
        assert_eq!(
            reserved(symbol::CHANNEL_BI).parse_next(&mut input).unwrap(),
            "<->"
        );
        assert_eq!(input, " rest");
    }

    #[test]
    fn test_reserved_mismatch() {
        let mut input = "Chan";
        assert!(reserved(keyword::SYSTEM).parse_next(&mut input).is_err());
    }
}
