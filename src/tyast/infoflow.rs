//! Information flow security labels.
//!
//! Fiducia uses a two-level lattice (`Low` / `High`) to track information flow
//! between memory regions and mappings. Data may flow upward (Low -> High) but
//! never downward (High -> Low), preventing information leaks.
//!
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
//!
//! Information-flow checking is at an initial stage, still under research:
//! today `fic` checks only that a mapping's label is at least its region's.
//! Language reference: [Information Flow](https://fiducia-lang.github.io/docs/lang-spec/checks/information-flow.html).

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::ast;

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

impl From<ast::SecurityLabel> for SecurityLabel {
    fn from(value: ast::SecurityLabel) -> Self {
        match value {
            ast::SecurityLabel::Low => SecurityLabel::Low,
            ast::SecurityLabel::High => SecurityLabel::High,
        }
    }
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
