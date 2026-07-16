//! Dense declaration ids — cheap, stable handles into a [`System`]'s
//! declaration vectors, for use by [`crate::pass::typecheck`] and future
//! type-resolution work (issue #279).
//!
//! Mirrors the `PDId`/`ChanId`/`RegionId` newtypes in the `CoreFi` `Lean4`
//! formalization (`Lean4Corefi/CoreFi/Syntax.lean`), which are looked up
//! via `Finmap`s rather than by name. Unlike that formalization (and unlike an
//! earlier draft of this design), these ids are **not** stored as fields on
//! the `Decl` structs themselves: `System::memory_regions`,
//! `protection_domains`, and `channels` are already `Vec`s in strict
//! declaration order that are never reordered after parsing, so an id is
//! just that declaration's index — always in sync by construction, with no
//! assignment pass, no parser changes, and no new fields on `ast/` structs.
//!
//! An id is only meaningful against the exact [`System`] it was derived
//! from (no stable ids across edits/reparses — out of scope per #279). See
//! [`crate::pass::ids::NameIndex`] for `name -> id` resolution.

use serde::Serialize;

use super::system::{MemoryRegionDecl, ProtectionDomainDecl};
use super::{ChannelDecl, System};

/// Dense id for a [`MemoryRegionDecl`]: its index in `System::memory_regions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct MrId(pub usize);

/// Dense id for a [`ProtectionDomainDecl`]: its index in `System::protection_domains`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct PdId(pub usize);

/// Dense id for a [`ChannelDecl`]: its index in `System::channels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ChanId(pub usize);

impl System {
    /// Look up a memory region by id.
    pub fn mr(&self, id: MrId) -> Option<&MemoryRegionDecl> {
        self.memory_regions.get(id.0)
    }

    /// Look up a protection domain by id.
    pub fn pd(&self, id: PdId) -> Option<&ProtectionDomainDecl> {
        self.protection_domains.get(id.0)
    }

    /// Look up a channel by id.
    pub fn chan(&self, id: ChanId) -> Option<&ChannelDecl> {
        self.channels.get(id.0)
    }

    /// All memory-region ids, in declaration order.
    pub fn mr_ids(&self) -> impl Iterator<Item = MrId> + '_ {
        (0..self.memory_regions.len()).map(MrId)
    }

    /// All protection-domain ids, in declaration order.
    pub fn pd_ids(&self) -> impl Iterator<Item = PdId> + '_ {
        (0..self.protection_domains.len()).map(PdId)
    }

    /// All channel ids, in declaration order.
    pub fn chan_ids(&self) -> impl Iterator<Item = ChanId> + '_ {
        (0..self.channels.len()).map(ChanId)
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
            MemoryRegion buf2(0x1000);
            ProtectionDomain client(100);
            ProtectionDomain server(200);
            Chan link = client <-> server;
            ",
        )
        .unwrap()
    }

    #[test]
    fn ids_match_declaration_order() {
        let system = sample_system();

        assert_eq!(system.mr_ids().collect::<Vec<_>>(), vec![MrId(0), MrId(1)]);
        assert_eq!(system.pd_ids().collect::<Vec<_>>(), vec![PdId(0), PdId(1)]);
        assert_eq!(system.chan_ids().collect::<Vec<_>>(), vec![ChanId(0)]);

        assert_eq!(system.mr(MrId(0)).unwrap().name, "buf");
        assert_eq!(system.mr(MrId(1)).unwrap().name, "buf2");
        assert_eq!(system.pd(PdId(0)).unwrap().name, "client");
        assert_eq!(system.pd(PdId(1)).unwrap().name, "server");
        assert_eq!(system.chan(ChanId(0)).unwrap().name, "link");
    }

    #[test]
    fn out_of_range_id_returns_none() {
        let system = sample_system();

        assert!(system.mr(MrId(2)).is_none());
        assert!(system.pd(PdId(2)).is_none());
        assert!(system.chan(ChanId(1)).is_none());
    }
}
