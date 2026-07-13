//! Semantic tokens for the Fiducia language server (#265/#272).
//!
//! Classification comes from [`crate::tokenize`], which scans raw text
//! against the compiler's own keyword/symbol tables — the same source of
//! truth the winnow parsers use — so highlighting can't drift from the
//! grammar the way the hand-maintained `TextMate` grammars could.

use tower_lsp::lsp_types::{SemanticToken, SemanticTokenType, SemanticTokensLegend};

use crate::tokenize::{tokenize, TokenKind};

/// Token-type legend advertised in `initialize` and referenced by index from
/// every [`SemanticToken::token_type`].
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TOKEN_TYPES.to_vec(),
        token_modifiers: Vec::new(),
    }
}

/// Not a standard LSP token type (there's no built-in "security label")
/// — clients that don't recognize a custom type in the legend simply skip
/// styling it, so this degrades gracefully to unstyled text.
const SECURITY_LABEL: SemanticTokenType = SemanticTokenType::new("securityLabel");

const TOKEN_TYPES: &[SemanticTokenType] = &[
    SemanticTokenType::KEYWORD,
    SemanticTokenType::TYPE,
    SemanticTokenType::OPERATOR,
    SemanticTokenType::NUMBER,
    SemanticTokenType::STRING,
    SemanticTokenType::COMMENT,
    SemanticTokenType::VARIABLE,
    SECURITY_LABEL,
];

fn token_type_index(kind: TokenKind) -> u32 {
    match kind {
        TokenKind::Keyword => 0,
        TokenKind::Type => 1,
        TokenKind::Operator => 2,
        TokenKind::Number => 3,
        TokenKind::String => 4,
        TokenKind::Comment => 5,
        TokenKind::Identifier => 6,
        TokenKind::SecurityLabel => 7,
    }
}

/// Compute LSP `SemanticToken`s (delta-encoded per the spec) for a document's text.
pub fn semantic_tokens(source: &str) -> Vec<SemanticToken> {
    let mut line_starts = vec![0usize];
    for (i, b) in source.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(i + 1);
        }
    }

    let to_line_col = |offset: usize| -> (u32, u32) {
        let line = match line_starts.binary_search(&offset) {
            Ok(l) => l,
            Err(l) => l - 1,
        };
        #[allow(clippy::cast_possible_truncation)]
        let col = (offset - line_starts[line]) as u32;
        #[allow(clippy::cast_possible_truncation)]
        let line = line as u32;
        (line, col)
    };

    let mut result = Vec::new();
    let (mut prev_line, mut prev_start) = (0u32, 0u32);

    for token in tokenize(source) {
        let (line, start) = to_line_col(token.span.start);
        #[allow(clippy::cast_possible_truncation)]
        let length = (token.span.end - token.span.start) as u32;

        let delta_line = line - prev_line;
        let delta_start = if delta_line == 0 {
            start - prev_start
        } else {
            start
        };

        result.push(SemanticToken {
            delta_line,
            delta_start,
            length,
            token_type: token_type_index(token.kind),
            token_modifiers_bitset: 0,
        });

        prev_line = line;
        prev_start = start;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_single_line_deltas() {
        let tokens = semantic_tokens("High MemoryRegion mr(0x1000);");
        // "High" at 0, "MemoryRegion" at 5, "mr" at 18, "(" at 20, "0x1000" at 21, ")" at 27, ";" at 28
        assert_eq!(tokens[0].delta_line, 0);
        assert_eq!(tokens[0].delta_start, 0);
        assert_eq!(tokens[1].delta_start, 5); // "MemoryRegion" starts at col 5
        assert_eq!(tokens[2].delta_start, 13); // "mr" starts at col 18, 18-5=13
    }

    #[test]
    fn test_multiline_resets_delta_start_to_absolute_column() {
        let tokens = semantic_tokens("Chan a;\nChan b;");
        // tokens: Chan, a, ; (line 0), Chan, b, ; (line 1) — second "Chan" is tokens[3]
        let second_chan = &tokens[3];
        assert_eq!(second_chan.delta_line, 1);
        assert_eq!(second_chan.delta_start, 0);
    }

    #[test]
    fn test_token_type_indices_match_legend_order() {
        assert_eq!(
            TOKEN_TYPES[token_type_index(TokenKind::Keyword) as usize],
            SemanticTokenType::KEYWORD
        );
        assert_eq!(
            TOKEN_TYPES[token_type_index(TokenKind::Type) as usize],
            SemanticTokenType::TYPE
        );
        assert_eq!(
            TOKEN_TYPES[token_type_index(TokenKind::Identifier) as usize],
            SemanticTokenType::VARIABLE
        );
        assert_eq!(
            TOKEN_TYPES[token_type_index(TokenKind::SecurityLabel) as usize],
            SECURITY_LABEL
        );
    }
}
