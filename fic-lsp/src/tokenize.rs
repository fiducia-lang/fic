//! Standalone tokenizer for editor semantic highlighting (#265/#272).
//!
//! `fic-lsp` needs to classify every token in a file — including keywords
//! and operators, which the AST discards once parsing succeeds — so editor
//! highlighting can be driven by the compiler's own keyword/symbol tables
//! instead of a second, hand-maintained `TextMate` grammar. This is a plain
//! scan over raw text (not a winnow parse): it doesn't need to build an AST,
//! just classify spans, so it's simpler and more tolerant of in-progress
//! (currently invalid) edits than reusing the winnow parsers directly.
//!
//! Lives in `fic-lsp` rather than `fic::parser` because nothing in the
//! compiler's own `discover -> parse -> pass -> codegen -> emit` pipeline
//! uses it — it's purely editor tooling, same reasoning as keeping the
//! async/LSP dependency stack out of the `fic` binary (see `main.rs`).

use std::ops::Range;

use fic::parser::{keyword, symbol};

/// Coarse token classification for editor semantic highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A reserved word other than a type name or security label (`MemoryRegion`, `struct`, ...).
    Keyword,
    /// A security label (`High`, `Low`) — split out from `Keyword` so themes
    /// can style it distinctly, matching the curated coloring the `TextMate`
    /// grammars already give these (see `editors/vscode/README.md`).
    SecurityLabel,
    /// A type-name keyword (`uint8`, `bool`, `Address`, ...).
    Type,
    /// An operator or punctuation symbol (`<->`, `&&`, `;`, ...).
    Operator,
    /// A decimal or `0x`-hex numeric literal.
    Number,
    /// A double-quoted string literal.
    String,
    /// A `//` line comment or `/* */` block comment.
    Comment,
    /// Any other identifier (channel/PD/MR names, variables, etc.).
    Identifier,
}

/// One classified token: its kind and byte span in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// The token's classification.
    pub kind: TokenKind,
    /// Byte span of the token in the source.
    pub span: Range<usize>,
}

/// Keywords that name a type (colored distinctly from other keywords).
const TYPE_KEYWORDS: &[&str] = &[
    keyword::BOOL,
    keyword::UINT,
    keyword::UINT8,
    keyword::UINT16,
    keyword::UINT32,
    keyword::UINT64,
    keyword::INT,
    keyword::INT8,
    keyword::INT16,
    keyword::INT32,
    keyword::INT64,
    keyword::VOID,
    keyword::BYTE,
    keyword::ADDRESS,
];

/// `High`/`Low` security labels — kept separate from [`GENERAL_KEYWORDS`] so
/// they classify as [`TokenKind::SecurityLabel`] instead of [`TokenKind::Keyword`].
const SECURITY_LABEL_KEYWORDS: &[&str] = &[keyword::HIGH, keyword::LOW];

/// All other reserved words. `sizeof` is parsed via `reserved("sizeof")` in
/// `parser/expr.rs` rather than a `keyword::` constant, so it's listed here
/// directly.
const GENERAL_KEYWORDS: &[&str] = &[
    keyword::MEMORY_REGION,
    keyword::PROTECTION_DOMAIN,
    keyword::SYSTEM,
    keyword::CHAN,
    keyword::SYNC,
    keyword::ASYNC,
    keyword::VIA,
    keyword::IMPORT,
    keyword::AS,
    keyword::MAPPING,
    keyword::IRQ,
    keyword::STRUCT,
    keyword::CONST,
    keyword::EVT,
    keyword::PROC,
    keyword::SKIP,
    keyword::DIVERT,
    keyword::DEFAULT,
    keyword::TRUE,
    keyword::FALSE,
    "sizeof",
];

/// Multi-character operators. Order matters: an operator that is itself a
/// prefix of a longer one (`|` before `||` before `|||`) must come *after*
/// the longer form so the greedy scan in [`tokenize`] matches the longest
/// operator first.
///
/// Single-character operators/punctuation — arithmetic (`+ - * / %`),
/// bitwise (`& | ^`), comparison (`< >`), channel send/receive (`! ?`),
/// struct field access (`.`), sequencing (`;`), brackets, etc. — are *not*
/// listed here: none of them are a prefix of a shorter operator that needs
/// disambiguating, so [`tokenize`]'s final catch-all (any unmatched
/// character becomes a one-byte [`TokenKind::Operator`]) already classifies
/// them correctly without needing an explicit entry.
const OPERATORS: &[&str] = &[
    symbol::CHANNEL_UNI,   // "-->"
    symbol::CHANNEL_BI,    // "<->"
    symbol::INTERLEAVE,    // "|||"
    symbol::EVENT_PREFIX,  // "->"
    symbol::EQUAL,         // "=="
    symbol::NOT_EQUAL,     // "!="
    symbol::LESS_EQUAL,    // "<="
    symbol::GREATER_EQUAL, // ">="
    symbol::LOGICAL_AND,   // "&&"
    symbol::LOGICAL_OR,    // "||"
    symbol::LEFT_SHIFT,    // "<<"
    symbol::RIGHT_SHIFT,   // ">>"
];

/// Tokenize Fiducia source text for editor semantic highlighting.
///
/// Tolerant of invalid/in-progress source: unterminated strings and
/// comments simply run to end-of-file rather than erroring, since this is
/// called on every keystroke.
pub fn tokenize(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < len {
        let c = bytes[i] as char;

        if c.is_whitespace() {
            i += 1;
            continue;
        }

        if src[i..].starts_with("//") {
            let end = src[i..].find('\n').map_or(len, |o| i + o);
            tokens.push(Token {
                kind: TokenKind::Comment,
                span: i..end,
            });
            i = end;
            continue;
        }

        if src[i..].starts_with("/*") {
            let end = src[i + 2..].find("*/").map_or(len, |o| i + 2 + o + 2);
            tokens.push(Token {
                kind: TokenKind::Comment,
                span: i..end,
            });
            i = end;
            continue;
        }

        if c == '"' {
            let end = src[i + 1..].find('"').map_or(len, |o| i + 1 + o + 1);
            tokens.push(Token {
                kind: TokenKind::String,
                span: i..end,
            });
            i = end;
            continue;
        }

        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i] as char == '_' || (bytes[i] as char).is_ascii_alphanumeric())
            {
                i += 1;
            }
            let word = &src[start..i];
            let kind = if TYPE_KEYWORDS.contains(&word) {
                TokenKind::Type
            } else if SECURITY_LABEL_KEYWORDS.contains(&word) {
                TokenKind::SecurityLabel
            } else if GENERAL_KEYWORDS.contains(&word) {
                TokenKind::Keyword
            } else {
                TokenKind::Identifier
            };
            tokens.push(Token {
                kind,
                span: start..i,
            });
            continue;
        }

        if c.is_ascii_digit() {
            let start = i;
            if c == '0' && bytes.get(i + 1).map(|&b| b as char) == Some('x') {
                i += 2;
                while i < len && ((bytes[i] as char).is_ascii_hexdigit() || bytes[i] as char == '_')
                {
                    i += 1;
                }
            } else {
                while i < len && ((bytes[i] as char).is_ascii_digit() || bytes[i] as char == '_') {
                    i += 1;
                }
            }
            tokens.push(Token {
                kind: TokenKind::Number,
                span: start..i,
            });
            continue;
        }

        if let Some(op) = OPERATORS.iter().find(|op| src[i..].starts_with(**op)) {
            let end = i + op.len();
            tokens.push(Token {
                kind: TokenKind::Operator,
                span: i..end,
            });
            i = end;
            continue;
        }

        tokens.push(Token {
            kind: TokenKind::Operator,
            span: i..i + 1,
        });
        i += 1;
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        tokenize(src).into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn test_tokenize_keyword() {
        assert_eq!(kinds("MemoryRegion"), vec![TokenKind::Keyword]);
        assert_eq!(kinds("struct"), vec![TokenKind::Keyword]);
    }

    #[test]
    fn test_tokenize_security_label() {
        assert_eq!(kinds("High"), vec![TokenKind::SecurityLabel]);
        assert_eq!(kinds("Low"), vec![TokenKind::SecurityLabel]);
    }

    #[test]
    fn test_tokenize_single_char_arithmetic_operators() {
        assert_eq!(
            kinds("+ - * / %"),
            vec![
                TokenKind::Operator,
                TokenKind::Operator,
                TokenKind::Operator,
                TokenKind::Operator,
                TokenKind::Operator,
            ]
        );
    }

    #[test]
    fn test_tokenize_sizeof_keyword() {
        assert_eq!(kinds("sizeof"), vec![TokenKind::Keyword]);
    }

    #[test]
    fn test_tokenize_type() {
        assert_eq!(kinds("uint8"), vec![TokenKind::Type]);
        assert_eq!(kinds("Address"), vec![TokenKind::Type]);
    }

    #[test]
    fn test_tokenize_identifier() {
        assert_eq!(kinds("ring_buffer_1"), vec![TokenKind::Identifier]);
    }

    #[test]
    fn test_tokenize_operators_longest_match() {
        assert_eq!(tokenize("<->").len(), 1);
        assert_eq!(tokenize("-->").len(), 1);
        assert_eq!(tokenize("|||").len(), 1);
        assert_eq!(tokenize("->").len(), 1);
        assert_eq!(kinds("&&"), vec![TokenKind::Operator]);
        assert_eq!(kinds("!"), vec![TokenKind::Operator]);
    }

    #[test]
    fn test_tokenize_number_hex() {
        let tokens = tokenize("0xFE00_0000");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Number);
        assert_eq!(tokens[0].span, 0..11);
    }

    #[test]
    fn test_tokenize_number_decimal() {
        assert_eq!(kinds("1234"), vec![TokenKind::Number]);
    }

    #[test]
    fn test_tokenize_string() {
        let tokens = tokenize(r#""rw""#);
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::String);
        assert_eq!(tokens[0].span, 0..4);
    }

    #[test]
    fn test_tokenize_line_comment() {
        let tokens = tokenize("// hello\nfoo");
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert_eq!(tokens[0].span, 0..8);
        assert_eq!(tokens[1].kind, TokenKind::Identifier);
    }

    #[test]
    fn test_tokenize_block_comment() {
        let tokens = tokenize("/* block */ foo");
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert_eq!(tokens[0].span, 0..11);
    }

    #[test]
    fn test_tokenize_unterminated_block_comment_runs_to_eof() {
        let tokens = tokenize("/* oops");
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].kind, TokenKind::Comment);
        assert_eq!(tokens[0].span, 0..7);
    }

    #[test]
    fn test_tokenize_full_snippet() {
        let tokens = tokenize("Chan o2d = a <-> dd via region<Rbd>;");
        let kinds: Vec<TokenKind> = tokens.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TokenKind::Keyword,    // Chan
                TokenKind::Identifier, // o2d
                TokenKind::Operator,   // =
                TokenKind::Identifier, // a
                TokenKind::Operator,   // <->
                TokenKind::Identifier, // dd
                TokenKind::Keyword,    // via
                TokenKind::Identifier, // region
                TokenKind::Operator,   // <
                TokenKind::Identifier, // Rbd
                TokenKind::Operator,   // >
                TokenKind::Operator,   // ;
            ]
        );
    }
}
