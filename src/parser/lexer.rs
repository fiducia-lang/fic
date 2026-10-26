//! Lexer primitives and keywords for the Fiducia language.
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers:
//! keywords, identifiers, numeric/string/boolean literals, file paths,
//! whitespace, and comment handling.

use std::path::PathBuf;

use winnow::ascii::{multispace1, till_line_ending};
use winnow::combinator::{alt, cut_err, delimited, not, peek, preceded, repeat, terminated};
use winnow::error::{ContextError, ModalResult, StrContext, StrContextValue};
use winnow::prelude::*;
use winnow::stream::{LocatingSlice, Location};
use winnow::token::{literal, one_of, take_till, take_until, take_while};

/// Result type alias for parser functions.
///
/// Wraps winnow's `ModalResult` with `ContextError` for rich diagnostics.
pub type PResult<T> = ModalResult<T, ContextError>;

/// Parser input type: a `&str` that tracks its own byte offset
/// (`winnow::stream::Location`), enabling `Parser::span()`/`with_span()`
/// and `current_token_start()` for span and error-position tracking.
pub type Input<'i> = LocatingSlice<&'i str>;

// ============================================================================
// Keywords
// ============================================================================

/// Reserved keyword constants shared across Fiducia parsers.
#[allow(missing_docs)] // self-evident string literals; per-item docs would be pure noise
pub mod keyword {
    /// Each keyword as a const, [`ALL`] and [`is`], from one list.
    macro_rules! keywords {
        ($($(#[$doc:meta])* $name:ident = $word:literal,)*) => {
            $($(#[$doc])* pub const $name: &str = $word;)*

            /// Every keyword.
            pub const ALL: &[&str] = &[$($name),*];

            /// Whether `word` is a keyword: a `match`, not a scan of [`ALL`].
            #[must_use]
            pub fn is(word: &str) -> bool {
                matches!(word, $($word)|*)
            }
        };
    }

    keywords! {
        // Security labels
        HIGH = "High",
        LOW = "Low",

        // Data and Expression keywords
        STRUCT = "struct",
        CONST = "const",

        // .fis keywords
        MEMORY_REGION = "MemoryRegion",
        PROTECTION_DOMAIN = "ProtectionDomain",
        SYSTEM = "System",
        CHAN = "Chan",

        // Channel labels
        SYNC = "Sync",
        ASYNC = "Async",
        VIA = "via",

        // Boolean literals
        BOOL = "bool",
        TRUE = "true",
        FALSE = "false",

        // Integer type keywords
        UINT = "uint",
        UINT8 = "uint8",
        UINT16 = "uint16",
        UINT32 = "uint32",
        UINT64 = "uint64",
        INT = "int",
        INT8 = "int8",
        INT16 = "int16",
        INT32 = "int32",
        INT64 = "int64",

        // Pointer types (removed — Fiducia has no pointer types)
        VOID = "void",

        // Scalar types
        BYTE = "byte",
        ADDRESS = "Address",

        // .fi keywords
        IMPORT = "import",
        AS = "as",
        MAPPING = "Mapping",
        IRQ = "irq",
        EVT = "evt",
        PROC = "proc",
        SKIP = "Skip",
        /// Divergence (self loop) keyword, replacing `Omega` (Ω) from `CoreFi` paper.
        DIVERT = "Div",
        DEFAULT = "default",
        DBG = "dbg",
    }
}

// ============================================================================
// Symbols
// ============================================================================

/// Operator and punctuation symbol constants.
#[allow(missing_docs)] // self-evident string literals; per-item docs would be pure noise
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
    /// Used as a separator between process expressions inside a body. The
    /// bare literal `;` is reserved for terminating a process declaration;
    /// reference this constant via `symbol::SEQUENTIAL` so the two roles
    /// read distinctly at call sites.
    pub const SEQUENTIAL: &str = ";";
    pub const CHOICE: &str = "[ ]";
    pub const SEND: &str = "!";
    pub const RECEIVE: &str = "?";

    // Arithmetic Operators
    pub const ADD: &str = "+";
    pub const SUB: &str = "-";
    pub const MUL: &str = "*";
    pub const DIV: &str = "/";
    pub const MOD: &str = "%";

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

/// Skip whitespace and comments (zero or more).
///
/// Handles spaces, tabs, newlines, `// line` comments, and `/* block */` comments.
pub fn ws(input: &mut Input<'_>) -> PResult<()> {
    repeat(0.., alt((multispace1.void(), line_comment, block_comment))).parse_next(input)
}

/// Parse a line comment: `// ...`
fn line_comment(input: &mut Input<'_>) -> PResult<()> {
    ("//", till_line_ending).void().parse_next(input)
}

/// Parse a block comment: `/* ... */`
fn block_comment(input: &mut Input<'_>) -> PResult<()> {
    ("/*", take_until(0.., "*/"), "*/").void().parse_next(input)
}

// ============================================================================
// Identifiers and Literals
// ============================================================================

/// Parse an identifier: a word that is not a keyword.
///
/// Returns the borrowed slice — no allocation on parse (or on backtrack).
/// Call sites that store the name in the AST take ownership there with
/// `.map(str::to_string)`.
pub fn identifier<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    word.verify(|name: &&str| !keyword::is(name))
        .context(StrContext::Expected(StrContextValue::Description(
            "an identifier, not a keyword",
        )))
        .parse_next(input)
}

/// A word, `[a-zA-Z_][a-zA-Z0-9_]*`: an identifier or a keyword.
fn word<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    (
        take_while(1, |c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
        .parse_next(input)
}

/// Parse the name of `name :` (a variable, parameter or carrier),
/// committed at the `:`.
pub fn binder<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    preceded(
        peek((word, ws, ':')),
        cut_err(identifier).context(StrContext::Label("variable name")),
    )
    .parse_next(input)
}

/// Parse an identifier whose first character is ASCII uppercase:
/// `UpperCamelCase`. Used for process names in declaration position
/// (`proc Name(...)`) and process references (`Name(args)`).
pub fn upper_identifier(input: &mut Input<'_>) -> PResult<String> {
    identifier
        .verify(|s: &&str| s.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
        .map(str::to_string)
        .parse_next(input)
}

/// Parse a hex literal: `0x[0-9a-fA-F][0-9a-fA-F_]*`.
///
/// Underscores are allowed as visual separators (e.g., `0xFE00_0000`) —
/// addresses are where grouping pays. Plain decimal positions use
/// `winnow::ascii::dec_uint` directly (digits only, no separators).
pub fn hex(input: &mut Input<'_>) -> PResult<u64> {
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

/// Parse a double-quoted string literal: `"..."`.
pub fn string_literal<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    delimited('"', take_till(0.., '"'), '"').parse_next(input)
}

/// Parse a text literal: `"..."` of printable ASCII, with the escapes
/// `\\`, `\"`, `\n` and `\t`; committed after the opening quote.
pub fn text(input: &mut Input<'_>) -> PResult<String> {
    let plain = one_of(|c: char| (' '..='~').contains(&c) && c != '"' && c != '\\');
    let escape = preceded(
        '\\',
        cut_err(alt((
            '\\'.value('\\'),
            '"'.value('"'),
            'n'.value('\n'),
            't'.value('\t'),
        )))
        .context(StrContext::Expected(StrContextValue::Description(
            "an escape: \\\\, \\\", \\n or \\t",
        ))),
    );
    preceded(
        '"',
        cut_err(terminated(
            repeat(0.., alt((plain, escape))).fold(String::new, |mut s, c| {
                s.push(c);
                s
            }),
            '"',
        ))
        .context(StrContext::Expected(StrContextValue::Description(
            "printable ASCII up to a closing '\"'",
        ))),
    )
    .parse_next(input)
}

/// Parse a boolean literal (`true` or `false`).
pub fn bool_literal(input: &mut Input<'_>) -> PResult<bool> {
    alt((
        reserved(keyword::TRUE).value(true),
        reserved(keyword::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a file path, as written up to the closing quote: what it names is
/// the front end's to decide, not the grammar's.
pub fn file_path(input: &mut Input<'_>) -> PResult<PathBuf> {
    take_till(1.., ['"', '\n'])
        .map(PathBuf::from)
        .parse_next(input)
}

// ============================================================================
// Keyword and Symbol Utilities
// ============================================================================

/// Parse a reserved token (keyword or symbol) as an exact literal match.
pub fn reserved<'i>(s: &'static str) -> impl FnMut(&mut Input<'i>) -> PResult<&'i str> {
    move |input: &mut Input<'i>| {
        terminated(
            literal(s),
            not(one_of(|c: char| c.is_ascii_alphanumeric() || c == '_')),
        )
        .parse_next(input)
    }
}

/// Zero-consuming parser returning the current byte offset — used to record
/// a reference site's offset (e.g. a channel's `sender`/`receiver`, a
/// mapping's region name) alongside its own span.
pub fn offset(input: &mut Input<'_>) -> PResult<usize> {
    Ok(input.current_token_start())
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
        let mut input = LocatingSlice::new("hello");
        ws(&mut input).unwrap();
        assert_eq!(*input, "hello");
    }

    #[test]
    fn test_ws_spaces_and_newlines() {
        let mut input = LocatingSlice::new("  \n\t rest");
        ws(&mut input).unwrap();
        assert_eq!(*input, "rest");
    }

    #[test]
    fn test_ws_line_comment() {
        let mut input = LocatingSlice::new("// comment\nrest");
        ws(&mut input).unwrap();
        assert_eq!(*input, "rest");
    }

    #[test]
    fn test_ws_block_comment() {
        let mut input = LocatingSlice::new("/* block */rest");
        ws(&mut input).unwrap();
        assert_eq!(*input, "rest");
    }

    #[test]
    fn test_ws_mixed() {
        let mut input = LocatingSlice::new("  // line\n  /* block */ \n rest");
        ws(&mut input).unwrap();
        assert_eq!(*input, "rest");
    }

    // --- Identifiers ---

    #[test]
    fn test_identifier_simple() {
        let mut input = LocatingSlice::new("foo rest");
        assert_eq!(identifier(&mut input).unwrap(), "foo");
        assert_eq!(*input, " rest");
    }

    #[test]
    fn a_keyword_is_not_an_identifier() {
        for kw in keyword::ALL {
            let mut input = LocatingSlice::new(*kw);
            assert!(identifier(&mut input).is_err(), "{kw}");
        }
        // Only a whole word is a keyword.
        let mut input = LocatingSlice::new("irq_count");
        assert_eq!(identifier(&mut input).unwrap(), "irq_count");
    }

    #[test]
    fn test_identifier_with_underscores() {
        let mut input = LocatingSlice::new("ring_buffer_1");
        assert_eq!(identifier(&mut input).unwrap(), "ring_buffer_1");
    }

    #[test]
    fn test_identifier_leading_underscore() {
        let mut input = LocatingSlice::new("_private");
        assert_eq!(identifier(&mut input).unwrap(), "_private");
    }

    #[test]
    fn test_identifier_rejects_leading_digit() {
        let mut input = LocatingSlice::new("123abc");
        assert!(identifier(&mut input).is_err());
    }

    #[test]
    fn test_upper_identifier_accepts_uppercase() {
        let mut input = LocatingSlice::new("Notified rest");
        assert_eq!(upper_identifier(&mut input).unwrap(), "Notified");
        assert_eq!(*input, " rest");
    }

    #[test]
    fn test_upper_identifier_rejects_lowercase() {
        let mut input = LocatingSlice::new("notified");
        assert!(upper_identifier(&mut input).is_err());
    }

    // --- Hex ---

    #[test]
    fn test_hex_basic() {
        let mut input = LocatingSlice::new("0x1000");
        assert_eq!(hex(&mut input).unwrap(), 0x1000);
    }

    #[test]
    fn test_hex_rejects_starting_underscore() {
        let mut input = LocatingSlice::new("0x_1000");
        assert!(hex(&mut input).is_err());
    }

    #[test]
    fn test_hex_with_underscores() {
        let mut input = LocatingSlice::new("0xFE00_0000");
        assert_eq!(hex(&mut input).unwrap(), 0xFE00_0000);
    }

    #[test]
    fn test_hex_uppercase() {
        let mut input = LocatingSlice::new("0xDEAD_BEEF");
        assert_eq!(hex(&mut input).unwrap(), 0xDEAD_BEEF);
    }

    #[test]
    fn test_hex_rejects_decimal() {
        let mut input = LocatingSlice::new("1000");
        assert!(hex(&mut input).is_err());
    }

    // --- String Literal ---

    #[test]
    fn test_string_literal_basic() {
        let mut input = LocatingSlice::new(r#""rw" rest"#);
        assert_eq!(string_literal(&mut input).unwrap(), "rw");
        assert_eq!(*input, " rest");
    }

    #[test]
    fn test_string_literal_empty() {
        let mut input = LocatingSlice::new(r#""""#);
        assert_eq!(string_literal(&mut input).unwrap(), "");
    }

    // --- Text ---

    #[test]
    fn text_unescapes() {
        let mut input = LocatingSlice::new(r#""a \"b\" \\ \n\t" rest"#);
        assert_eq!(text(&mut input).unwrap(), "a \"b\" \\ \n\t");
        assert_eq!(*input, " rest");
    }

    #[test]
    fn text_rejects_an_unknown_escape() {
        let mut input = LocatingSlice::new(r#""\x""#);
        assert!(text(&mut input).is_err());
    }

    #[test]
    fn text_rejects_a_raw_newline() {
        let mut input = LocatingSlice::new("\"a\nb\"");
        assert!(text(&mut input).is_err());
    }

    // --- Bool Literal ---

    #[test]
    fn test_bool_true() {
        let mut input = LocatingSlice::new("true");
        assert!(bool_literal(&mut input).unwrap());
    }

    #[test]
    fn test_bool_false() {
        let mut input = LocatingSlice::new("false");
        assert!(!bool_literal(&mut input).unwrap());
    }

    #[test]
    fn test_bool_rejects_other() {
        let mut input = LocatingSlice::new("yes");
        assert!(bool_literal(&mut input).is_err());
    }

    // --- File Path ---

    #[test]
    fn test_file_path_c() {
        let mut input = LocatingSlice::new("eth.c");
        assert_eq!(file_path(&mut input).unwrap(), PathBuf::from("eth.c"));
    }

    #[test]
    fn test_file_path_takes_any_path_up_to_the_quote() {
        // What the file is, the front end decides; the grammar takes the path.
        for path in ["foo.py", "drivers/driver.rs", "c/util.h"] {
            let mut input = LocatingSlice::new(path);
            assert_eq!(
                file_path(&mut input).unwrap(),
                PathBuf::from(path),
                "{path}"
            );
        }
        let mut input = LocatingSlice::new("\"eth.c\"");
        assert!(file_path(&mut input).is_err(), "a quote is not a path");
    }

    // --- Reserved ---

    #[test]
    fn test_reserved_keyword() {
        let mut input = LocatingSlice::new("Mapping rest");
        assert_eq!(
            reserved(keyword::MAPPING).parse_next(&mut input).unwrap(),
            "Mapping"
        );
        assert_eq!(*input, " rest");
    }

    #[test]
    fn test_reserved_symbol() {
        let mut input = LocatingSlice::new("<-> rest");
        assert_eq!(
            reserved(symbol::CHANNEL_BI).parse_next(&mut input).unwrap(),
            "<->"
        );
        assert_eq!(*input, " rest");
    }

    #[test]
    fn test_reserved_mismatch() {
        let mut input = LocatingSlice::new("Chan");
        assert!(reserved(keyword::SYSTEM).parse_next(&mut input).is_err());
    }
}
