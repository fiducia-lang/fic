//! Information flow security labels.
//!
//! Fiducia's labels, `Low` and `High` on the lattice `Low ≤ High`, which
//! memory regions (`.fis`) and mappings (`.fi`) carry; `Low` when omitted.
//! The language reference has the rule the labels enforce:
//! [Information Flow](https://fiducia-lang.github.io/docs/lang-spec/checks/information-flow.html).

use serde::{Deserialize, Serialize};
use std::fmt;

/// A two-level security label for information flow control.
///
/// `Low` data can flow anywhere; `High` data must stay at `High`.
///
/// ```
/// use fic::ast::SecurityLabel;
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
