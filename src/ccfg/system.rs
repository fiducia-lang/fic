//! The project's graphs: one [`Orchestration`] per program, by the
//! program's id. Declarations are not copied here: a label or guard names
//! them by `tast`'s ids, and a backend reads them from `tast`.

use serde::Serialize;

use crate::rast::{IdVec, ProgId};

use super::label::Graph;

/// Every program's graphs.
#[derive(Debug, Clone, Serialize)]
pub struct System {
    /// One per program, as `tast`'s `programs`; `None` for a program with
    /// no processes, which binds no entry point.
    pub programs: IdVec<ProgId, Option<Orchestration>>,
}

/// One protection domain's behaviour: one graph per bound Microkit entry
/// point.
#[derive(Debug, Clone, Serialize)]
pub struct Orchestration {
    /// `microkit.init`'s graph.
    pub init: Graph,
    /// `microkit.notified`'s graph.
    pub notified: Graph,
}
