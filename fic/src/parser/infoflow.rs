//! Information flow security labels.
//!
//! Fiducia uses a two-level lattice (`Low` / `High`) to track information flow
//! between memory regions and mappings. Data may flow upward (Low -> High) but
//! never downward (High -> Low), preventing information leaks.

use serde::{Deserialize, Serialize};
use std::fmt;

use super::lexer::{keyword, reserved, PResult};
use winnow::{Parser, combinator::alt};

// ============================================================================
// Security Labels
// ============================================================================

/// A two-level security label for information flow control.
///
/// `Low` data can flow anywhere; `High` data must stay at `High`.
///
/// ```
/// use fic::parser::SecurityLabel;
///
/// assert!(SecurityLabel::Low.flows_to(&SecurityLabel::High));
/// assert!(!SecurityLabel::High.flows_to(&SecurityLabel::Low));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecurityLabel {
    /// Low-security (public) data.
    Low,
    /// High-security (confidential) data.
    High,
}

impl SecurityLabel {
    /// Check if information can flow from `self` to `target`.
    ///
    /// - Low -> Low: OK
    /// - Low -> High: OK (upward flow is safe)
    /// - High -> High: OK
    /// - High -> Low: **rejected** (information leak)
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

/// Parse a security label keyword (`High` or `Low`).
pub fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        reserved(keyword::HIGH).value(SecurityLabel::High),
        reserved(keyword::LOW).value(SecurityLabel::Low),
    ))
    .parse_next(input)
}
