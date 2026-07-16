//! Name -> dense-id resolution over a [`System`] (issue #279).
//!
//! `ChannelDecl.sender`/`.receiver` and other references in the AST are
//! plain `String` names; this module gives `pass::typecheck` (and future
//! type-resolution work) a `name -> id -> &Decl` path via [`MrId`]/[`PdId`]/
//! [`ChanId`] (`ast::ids`) without touching
//! [`crate::pass::resolve::SymbolTable`], whose by-reference,
//! all-or-nothing `Result<SymbolTable, Diagnostics>` shape is left alone
//! here — migrating it onto ids is a follow-up.

use std::collections::HashMap;

use crate::ast::{ChanId, MrId, PdId, System};

/// Name -> id indices, built once from a [`System`] for O(1) resolution.
pub struct NameIndex<'s> {
    pds: HashMap<&'s str, PdId>,
    mrs: HashMap<&'s str, MrId>,
    chans: HashMap<&'s str, ChanId>,
}

impl<'s> NameIndex<'s> {
    /// Build a name index over `system`, one pass over each declaration vector.
    pub fn build(system: &'s System) -> Self {
        let pds = system
            .protection_domains
            .iter()
            .zip(system.pd_ids())
            .map(|(pd, id)| (pd.name.as_str(), id))
            .collect();
        let mrs = system
            .memory_regions
            .iter()
            .zip(system.mr_ids())
            .map(|(mr, id)| (mr.name.as_str(), id))
            .collect();
        let chans = system
            .channels
            .iter()
            .zip(system.chan_ids())
            .map(|(ch, id)| (ch.name.as_str(), id))
            .collect();
        Self { pds, mrs, chans }
    }

    /// Resolve a protection domain name to its id.
    pub fn pd(&self, name: &str) -> Option<PdId> {
        self.pds.get(name).copied()
    }

    /// Resolve a memory region name to its id.
    pub fn mr(&self, name: &str) -> Option<MrId> {
        self.mrs.get(name).copied()
    }

    /// Resolve a channel name to its id.
    pub fn chan(&self, name: &str) -> Option<ChanId> {
        self.chans.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    fn sample_system() -> System {
        parse_system(
            "
            MemoryRegion buf(0x1000);
            ProtectionDomain client(100);
            ProtectionDomain server(200);
            Chan link = client <-> server;
            ",
        )
        .unwrap()
    }

    #[test]
    fn resolves_every_declared_name() {
        let system = sample_system();
        let names = NameIndex::build(&system);

        assert_eq!(names.mr("buf"), Some(MrId(0)));
        assert_eq!(names.pd("client"), Some(PdId(0)));
        assert_eq!(names.pd("server"), Some(PdId(1)));
        assert_eq!(names.chan("link"), Some(ChanId(0)));

        assert_eq!(names.mr("nonexistent"), None);
        assert_eq!(names.pd("nonexistent"), None);
        assert_eq!(names.chan("nonexistent"), None);
    }

    #[test]
    fn id_round_trips_to_decl_via_system() {
        let system = sample_system();
        let names = NameIndex::build(&system);

        let id = names.pd("server").unwrap();
        let decl = system.pd(id).unwrap();
        assert_eq!(decl.name, "server");
    }
}
