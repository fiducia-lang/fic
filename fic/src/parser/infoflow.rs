//! Information flow security labels.
//!
//! Fiducia uses a two-level lattice (`Low` / `High`) to track information flow
//! between memory regions and mappings. Data may flow upward (Low -> High) but
//! never downward (High -> Low), preventing information leaks.
//!
//! <!-- spec-begin: Security Labels -->
//! ## Security Labels
//!
//! Both memory regions (`.fis`) and mappings (`.fi`) carry an optional security label:
//!
//! | Label  | Meaning             | Default |
//! |--------|---------------------|---------|
//! | `Low`  | Public / unclassified | Yes   |
//! | `High` | Confidential          | No    |
//!
//! If the label is omitted, `Low` is assumed.
//!
//! ```text
//! High MemoryRegion secret(0x1000);   // confidential
//! MemoryRegion public(0x1000);        // Low by default
//! ```
//! <!-- spec-end -->

use serde::{Deserialize, Serialize};
use std::fmt;

use super::lexer::{keyword, reserved, PResult};
use winnow::{combinator::alt, Parser};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum SecurityLabel {
    /// Low-security (public) data.
    #[default]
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
            (SecurityLabel::Low, _) | (SecurityLabel::High, SecurityLabel::High) => true,
            (SecurityLabel::High, SecurityLabel::Low) => false,
        }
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
