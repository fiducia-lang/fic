//! The project's graphs: one [`Orchestration`] per program, by the
//! program's id. Declarations are not copied here: a label or guard names
//! them by `tast`'s ids, and a backend reads them from `tast`.

use serde::Serialize;

use crate::base::{ChanId, IdVec, PdId};

use super::graph::Ccfg;
use super::ring::Ring;

/// Every program's graphs.
#[derive(Debug, Clone, Serialize)]
pub struct System {
    /// One per program, as `tast`'s `programs`: every program binds both
    /// mandatory entry points.
    pub programs: IdVec<PdId, Orchestration>,
    /// Each channel's ring, by the channel's id; `None` for an unbuffered
    /// channel.
    pub rings: IdVec<ChanId, Option<Ring>>,
}

/// One protection domain's behaviour: one graph per bound Microkit entry
/// point.
#[derive(Debug, Clone, Serialize)]
pub struct Orchestration {
    /// `microkit.init`'s graph.
    pub init: Ccfg,
    /// `microkit.notified`'s graph.
    pub notified: Ccfg,
    /// `microkit.protected`'s graph, if the program binds it.
    pub protected: Option<Ccfg>,
}
