//! Lexer primitives and keywords for the Fiducia language.
//!
//! This module provides shared tokenization utilities used by all Fiducia parsers:
//! keywords, identifiers, numeric/string/boolean literals, file paths,
//! whitespace, and comment handling.

use std::path::PathBuf;

use winnow::ascii::{multispace1, till_line_ending};
use winnow::combinator::{alt, cut_err, delimited, fail, not, preceded, repeat, terminated};
use winnow::error::{ContextError, ModalResult, StrContext, StrContextValue};
use winnow::prelude::*;
use winnow::stream::{LocatingSlice, Location, Stateful};
use winnow::token::{literal, one_of, take_till, take_until, take_while};

/// Result type alias for parser functions.
///
/// Wraps winnow's `ModalResult` with `ContextError` for rich diagnostics.
pub type PResult<T> = ModalResult<T, ContextError>;

/// Parser input type: a `&str` that tracks its own byte offset
/// (`winnow::stream::Location`), enabling `Parser::span()`/`with_span()`
/// and `current_token_start()` for span and error-position tracking, plus
/// a recursion-depth counter (see [`DepthState`]/[`guard_depth`]) guarding
/// against stack overflow on adversarially-nested `.fis`/`.fi` input.
pub type Input<'i> = Stateful<LocatingSlice<&'i str>, DepthState>;

/// Construct a fresh input at the start of `s`, with the recursion depth
/// counter reset to zero. Free function, not an inherent `Input::new` —
/// `Stateful` is defined in `winnow`, and Rust's orphan rule blocks
/// inherent impls on an external type regardless of local type parameters.
pub fn new_input(s: &str) -> Input<'_> {
    Stateful {
        input: LocatingSlice::new(s),
        state: DepthState::default(),
    }
}

/// Tracks how many levels deep the parser is inside a genuinely-recursive
/// grammar construct (parenthesized sub-expressions/sub-processes, or
/// nested function-call arguments) — *not* a count of total parser calls.
/// [`guard_depth`] increments/checks/decrements this at the sole re-entry
/// point of each such construct, so a long *flat* input (e.g. a 1000-term
/// sum, a 1000-branch choice) never grows it past 1: each guarded call
/// returns before the next one begins.
///
/// Deliberately a plain `Copy` counter, not an RAII drop-guard:
/// `Stateful<I, S>` only derives `Copy` when both `I` and `S` are `Copy`,
/// and `parser::recovery::parse_with_recovery`'s checkpoint/restore
/// (`let checkpoint = remaining; ...; remaining = checkpoint;`) relies on
/// `Input: Copy` — Rust doesn't allow a type to be both `Copy` and `Drop`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DepthState {
    depth: u32,
}

/// Wrap a parser that is the sole re-entry point of a recursive grammar
/// construct (e.g. `expr::operand`, `process::atom`) with a depth check.
/// Increments on entry and decrements on every exit — success or failure,
/// since `parse_next` returns a `Result` and never unwinds — failing with
/// a `cut_err`-committed diagnostic once `max_depth` is exceeded. This
/// turns adversarially-deep nesting into an ordinary `Diagnostic` via
/// `recovery.rs`'s existing skip-to-next-`;` recovery, instead of a crash.
///
/// `max_depth` is a parameter, not a shared constant, deliberately: how
/// much Rust stack one level of nesting costs depends on how many frames
/// the grammar chains together per level, which varies a lot by
/// call-site. Measured directly (debug build, default test-thread stack):
/// `expr::operand`'s heaviest chain (`operand -> call_expr -> parse ->
/// expression -> operand`) survives 100 levels but overflows at 128;
/// `process::atom`'s chain (atom ->
/// process -> choices -> guard -> prefixed -> atom) is ~3x heavier per
/// level and reliably overflows the stack somewhere between 80 and 100
/// levels — a shared "one size fits all" constant tuned for the light
/// case would silently be unsafe for the heavy one. Each call site picks
/// its own value with a comment recording how it was measured.
pub(crate) fn guard_depth<'i, O>(
    mut parser: impl FnMut(&mut Input<'i>) -> PResult<O>,
    max_depth: u32,
) -> impl FnMut(&mut Input<'i>) -> PResult<O> {
    move |input: &mut Input<'i>| {
        input.state.depth += 1;
        if input.state.depth > max_depth {
            input.state.depth -= 1;
            return cut_err(fail)
                .context(StrContext::Label("nesting depth"))
                .context(StrContext::Expected(StrContextValue::Description(
                    "expression/process nesting too deep — likely malformed or adversarial input",
                )))
                .parse_next(input);
        }
        let result = parser(input);
        input.state.depth -= 1;
        result
    }
}

// ============================================================================
// Keywords
// ============================================================================

/// Reserved keyword constants shared across Fiducia parsers.
#[allow(missing_docs)] // self-evident string literals; per-item docs would be pure noise
pub mod keyword {
    // Security labels
    pub const HIGH: &str = "High";
    pub const LOW: &str = "Low";

    // Data and Expression keywords
    pub const STRUCT: &str = "struct";
    pub const CONST: &str = "const";

    // .fis keywords
    pub const MEMORY_REGION: &str = "MemoryRegion";
    pub const PROTECTION_DOMAIN: &str = "ProtectionDomain";
    pub const SYSTEM: &str = "System";
    pub const CHAN: &str = "Chan";

    // Channel labels
    pub const SYNC: &str = "Sync";
    pub const ASYNC: &str = "Async";
    pub const VIA: &str = "via";

    // Boolean literals
    pub const BOOL: &str = "bool";
    pub const TRUE: &str = "true";
    pub const FALSE: &str = "false";

    // Integer type keywords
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

    // Pointer types (removed — Fiducia has no pointer types)
    pub const VOID: &str = "void";

    // Scalar types
    pub const BYTE: &str = "byte";
    pub const ADDRESS: &str = "Address";

    // .fi keywords
    pub const IMPORT: &str = "import";
    pub const AS: &str = "as";
    pub const MAPPING: &str = "Mapping";
    pub const IRQ: &str = "irq";
    pub const EVT: &str = "evt";
    pub const PROC: &str = "proc";
    pub const SKIP: &str = "Skip";
    /// Divergence (self loop) keyword, replacing `Omega` (Ω) from `CoreFi` paper.
    pub const DIVERT: &str = "Div";
    pub const DEFAULT: &str = "default";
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

/// Parse an identifier: `[a-zA-Z_][a-zA-Z0-9_]*`.
///
/// Returns the borrowed slice — no allocation on parse (or on backtrack).
/// Call sites that store the name in the AST take ownership there with
/// `.map(str::to_string)`.
pub fn identifier<'i>(input: &mut Input<'i>) -> PResult<&'i str> {
    (
        take_while(1, |c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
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

/// Parse a boolean literal (`true` or `false`).
pub fn bool_literal(input: &mut Input<'_>) -> PResult<bool> {
    alt((
        reserved(keyword::TRUE).value(true),
        reserved(keyword::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a file path: `name.ext` where ext is `c`, `h`, or `rs`.
pub fn file_path(input: &mut Input<'_>) -> PResult<PathBuf> {
    (take_till(1.., '.'), ".", alt(("c", "h", "rs")))
        .take()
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
        let mut input = new_input("hello");
        ws(&mut input).unwrap();
        assert_eq!(**input, "hello");
    }

    #[test]
    fn test_ws_spaces_and_newlines() {
        let mut input = new_input("  \n\t rest");
        ws(&mut input).unwrap();
        assert_eq!(**input, "rest");
    }

    #[test]
    fn test_ws_line_comment() {
        let mut input = new_input("// comment\nrest");
        ws(&mut input).unwrap();
        assert_eq!(**input, "rest");
    }

    #[test]
    fn test_ws_block_comment() {
        let mut input = new_input("/* block */rest");
        ws(&mut input).unwrap();
        assert_eq!(**input, "rest");
    }

    #[test]
    fn test_ws_mixed() {
        let mut input = new_input("  // line\n  /* block */ \n rest");
        ws(&mut input).unwrap();
        assert_eq!(**input, "rest");
    }

    // --- Identifiers ---

    #[test]
    fn test_identifier_simple() {
        let mut input = new_input("foo rest");
        assert_eq!(identifier(&mut input).unwrap(), "foo");
        assert_eq!(**input, " rest");
    }

    #[test]
    fn test_identifier_with_underscores() {
        let mut input = new_input("ring_buffer_1");
        assert_eq!(identifier(&mut input).unwrap(), "ring_buffer_1");
    }

    #[test]
    fn test_identifier_leading_underscore() {
        let mut input = new_input("_private");
        assert_eq!(identifier(&mut input).unwrap(), "_private");
    }

    #[test]
    fn test_identifier_rejects_leading_digit() {
        let mut input = new_input("123abc");
        assert!(identifier(&mut input).is_err());
    }

    #[test]
    fn test_upper_identifier_accepts_uppercase() {
        let mut input = new_input("Notified rest");
        assert_eq!(upper_identifier(&mut input).unwrap(), "Notified");
        assert_eq!(**input, " rest");
    }

    #[test]
    fn test_upper_identifier_rejects_lowercase() {
        let mut input = new_input("notified");
        assert!(upper_identifier(&mut input).is_err());
    }

    // --- Hex ---

    #[test]
    fn test_hex_basic() {
        let mut input = new_input("0x1000");
        assert_eq!(hex(&mut input).unwrap(), 0x1000);
    }

    #[test]
    fn test_hex_rejects_starting_underscore() {
        let mut input = new_input("0x_1000");
        assert!(hex(&mut input).is_err());
    }

    #[test]
    fn test_hex_with_underscores() {
        let mut input = new_input("0xFE00_0000");
        assert_eq!(hex(&mut input).unwrap(), 0xFE00_0000);
    }

    #[test]
    fn test_hex_uppercase() {
        let mut input = new_input("0xDEAD_BEEF");
        assert_eq!(hex(&mut input).unwrap(), 0xDEAD_BEEF);
    }

    #[test]
    fn test_hex_rejects_decimal() {
        let mut input = new_input("1000");
        assert!(hex(&mut input).is_err());
    }

    // --- String Literal ---

    #[test]
    fn test_string_literal_basic() {
        let mut input = new_input(r#""rw" rest"#);
        assert_eq!(string_literal(&mut input).unwrap(), "rw");
        assert_eq!(**input, " rest");
    }

    #[test]
    fn test_string_literal_empty() {
        let mut input = new_input(r#""""#);
        assert_eq!(string_literal(&mut input).unwrap(), "");
    }

    // --- Bool Literal ---

    #[test]
    fn test_bool_true() {
        let mut input = new_input("true");
        assert!(bool_literal(&mut input).unwrap());
    }

    #[test]
    fn test_bool_false() {
        let mut input = new_input("false");
        assert!(!bool_literal(&mut input).unwrap());
    }

    #[test]
    fn test_bool_rejects_other() {
        let mut input = new_input("yes");
        assert!(bool_literal(&mut input).is_err());
    }

    // --- File Path ---

    #[test]
    fn test_file_path_c() {
        let mut input = new_input("eth.c");
        assert_eq!(file_path(&mut input).unwrap(), PathBuf::from("eth.c"));
    }

    #[test]
    fn test_file_path_rs() {
        let mut input = new_input("driver.rs");
        assert_eq!(file_path(&mut input).unwrap(), PathBuf::from("driver.rs"));
    }

    #[test]
    fn test_file_path_rejects_other_ext() {
        let mut input = new_input("foo.py");
        assert!(file_path(&mut input).is_err());
    }

    // --- Reserved ---

    #[test]
    fn test_reserved_keyword() {
        let mut input = new_input("Mapping rest");
        assert_eq!(
            reserved(keyword::MAPPING).parse_next(&mut input).unwrap(),
            "Mapping"
        );
        assert_eq!(**input, " rest");
    }

    #[test]
    fn test_reserved_symbol() {
        let mut input = new_input("<-> rest");
        assert_eq!(
            reserved(symbol::CHANNEL_BI).parse_next(&mut input).unwrap(),
            "<->"
        );
        assert_eq!(**input, " rest");
    }

    #[test]
    fn test_reserved_mismatch() {
        let mut input = new_input("Chan");
        assert!(reserved(keyword::SYSTEM).parse_next(&mut input).is_err());
    }
}
