//! Parser for information flow security label keywords.
//!
//! See [`crate::ast::infoflow`] for the `SecurityLabel` type documentation.
//!
//! ```text
//! High MemoryRegion secret(0x1000);   // confidential
//! MemoryRegion public(0x1000);        // Low by default
//! ```

use super::lexer::{keyword, reserved, PResult};
use crate::ast::SecurityLabel;
use winnow::{combinator::alt, Parser};

/// Parse a security label keyword (`High` or `Low`).
pub fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        reserved(keyword::HIGH).value(SecurityLabel::High),
        reserved(keyword::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}
