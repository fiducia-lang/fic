use serde::{Deserialize, Serialize};
use std::fmt;

use super::lexer::{keyword, reserved, PResult};
use winnow::{Parser, combinator::alt};

// ============================================================================
// Security Labels
// ============================================================================
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecurityLabel {
    Low,
    High,
}

impl SecurityLabel {
    /// Check if information can flow from self to target
    /// Low → Low: OK, Low → High: OK (upward flow is safe)
    /// High → High: OK, High → Low: ERROR (information leak)
    pub fn flows_to(&self, target: &SecurityLabel) -> bool {
        match (self, target) {
            (SecurityLabel::Low, _) => true,
            (SecurityLabel::High, SecurityLabel::High) => true,
            (SecurityLabel::High, SecurityLabel::Low) => false,
        }
    }
}

impl Default for SecurityLabel {
    fn default() -> Self {
        SecurityLabel::Low
    }
}

impl fmt::Display for SecurityLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecurityLabel::Low => write!(f, "Low"),
            SecurityLabel::High => write!(f, "High"),
        }
    }
}

// ============================================================================
// Security Labels Parser
// ============================================================================

/// Parse a security label (High or Low)
pub fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        reserved(keyword::HIGH).value(SecurityLabel::High),
        reserved(keyword::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}