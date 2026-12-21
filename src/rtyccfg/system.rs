use crate::rtyccfg::graph::Ccfg;

/// One protection domain's behaviour: one graph per bound Microkit entry
/// point.
#[derive(Debug, Clone)]
pub struct Orchestration {
    /// `microkit.init`'s graph.
    pub init: Ccfg,
    /// `microkit.notified`'s graph.
    pub notified: Ccfg,
    /// `microkit.protected`'s graph, if the program binds it.
    pub protected: Option<Ccfg>,
}

pub struct System {
    pub programs: Vec<Orchestration>,
}
