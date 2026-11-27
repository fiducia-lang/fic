use crate::tyast;

#[derive(Clone, Eq, PartialEq, Debug)]
pub enum SecurityLabel {
    /// Low-security (public) data.
    Low,
    /// High-security (confidential) data.
    High,
}

impl From<tyast::SecurityLabel> for SecurityLabel {
    fn from(value: tyast::SecurityLabel) -> Self {
        match value {
            tyast::SecurityLabel::High => SecurityLabel::High,
            tyast::SecurityLabel::Low => SecurityLabel::Low,
        }
    }
}
