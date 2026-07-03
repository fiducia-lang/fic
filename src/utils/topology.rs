//! Shared PD/channel topology primitive.
//!
//! `pass::welltyped` and `emit::dot` each independently collected a
//! `System`'s protection-domain names (in declaration order) and its
//! channels to build their own graphs — a dependency graph for WF2's cycle
//! check, a communication graph for the DOT renderer. [`SystemTopology`]
//! extracts that shared collection step (#151); each caller still builds its
//! own graph from the raw data, since the two need opposite edge directions.

use std::collections::HashMap;

use crate::parser::ast::{ChannelDecl, System};

/// Declaration-order PD names/index and channel list for a [`System`].
///
/// Only the direction-agnostic pieces live here: PD names in source order,
/// a name → index map for O(1) lookups, and the channel declarations
/// themselves. Callers build whatever directed graph they need on top of
/// this (e.g. `welltyped`'s receiver→sender dependency edges vs. `dot`'s
/// sender→receiver communication edges).
pub struct SystemTopology<'s> {
    /// PD names in declaration order, deduplicated.
    pub pd_names: Vec<&'s str>,
    /// PD name -> position in `pd_names`.
    pub pd_index: HashMap<&'s str, usize>,
    /// Channel declarations, in declaration order.
    pub channels: Vec<&'s ChannelDecl>,
}

impl<'s> SystemTopology<'s> {
    /// Collect `system`'s protection domains and channels.
    pub fn from_system(system: &'s System) -> Self {
        let mut pd_index = HashMap::new();
        let mut pd_names = Vec::new();
        for pd in &system.protection_domains {
            if !pd_index.contains_key(pd.name.as_str()) {
                pd_index.insert(pd.name.as_str(), pd_names.len());
                pd_names.push(pd.name.as_str());
            }
        }

        Self {
            pd_names,
            pd_index,
            channels: system.channels.iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_system;

    #[test]
    fn collects_pds_and_channels_in_declaration_order() {
        let system = parse_system(
            "ProtectionDomain b(10);\n\
             ProtectionDomain a(20);\n\
             Chan ch1 = b <-> a;",
        )
        .unwrap();
        let topo = SystemTopology::from_system(&system);

        assert_eq!(topo.pd_names, vec!["b", "a"]);
        assert_eq!(topo.pd_index.get("b"), Some(&0));
        assert_eq!(topo.pd_index.get("a"), Some(&1));
        assert_eq!(topo.channels.len(), 1);
        assert_eq!(topo.channels[0].name, "ch1");
    }

    #[test]
    fn empty_system_has_no_pds_or_channels() {
        let system = parse_system("").unwrap();
        let topo = SystemTopology::from_system(&system);

        assert!(topo.pd_names.is_empty());
        assert!(topo.pd_index.is_empty());
        assert!(topo.channels.is_empty());
    }
}
