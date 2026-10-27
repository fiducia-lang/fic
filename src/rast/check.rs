//! The rules over a whole set of declarations, each run once, over the
//! arena, when the set is complete: no struct contains itself, once the
//! structs resolve; a channel's buffer region backs that channel alone and
//! is not also mapped, once every program's mappings are in. Each rule on a
//! single declaration is checked as it resolves (`system.rs`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::Path;

use crate::base::{ChanId, MappingId, MrId, StructId, TypeRef};
use crate::error::Diagnostic;

use super::env::Env;

/// No struct contains itself, directly or through arrays; reported at each
/// struct on a cycle, with the path from it.
pub(super) fn recursive_structs(env: &Env, errors: &mut Vec<Diagnostic>) {
    for (id, s) in env.structs.iter_enumerated() {
        if let Some(path) = cycle(env, id, &mut Vec::new()) {
            let path: Vec<&str> = path.iter().map(|&s| env.structs[s].name.as_str()).collect();
            errors.push(Diagnostic::at(
                format!(
                    "recursive struct: {} — a struct may not contain itself (directly or indirectly)",
                    path.join(" → ")
                ),
                s.span.clone(),
                env.file.as_str(),
            ));
        }
    }
}

/// A depth-first walk over struct-typed fields, through arrays: the path
/// (`A → B → A`) the first time a struct on it recurs.
fn cycle(env: &Env, s: StructId, visiting: &mut Vec<StructId>) -> Option<Vec<StructId>> {
    if visiting.contains(&s) {
        let mut path = visiting.clone();
        path.push(s);
        return Some(path);
    }
    visiting.push(s);
    for f in &env.structs[s].fields {
        let mut ty = &f.ty;
        while let TypeRef::Array { elem, .. } = ty {
            ty = elem;
        }
        if let TypeRef::Struct(inner) = ty {
            if let Some(path) = cycle(env, *inner, visiting) {
                return Some(path);
            }
        }
    }
    visiting.pop();
    None
}

/// Who uses a memory region.
enum Claim {
    /// The buffer of a channel.
    Buffer(ChanId),
    /// A PD's explicit mapping.
    Mapping(MappingId),
}

/// A channel's buffer region backs that channel alone, reported at its
/// last channel, and is not also mapped explicitly, reported at its last
/// claim; each broken rule reported, channels and PDs named in order. A
/// region only mapped may be mapped by several PDs.
pub(super) fn regions(env: &Env, errors: &mut Vec<Diagnostic>) {
    let mut claims: BTreeMap<MrId, Vec<Claim>> = BTreeMap::new();
    let mut buffers = HashSet::new();
    for (id, ch) in env.chans.iter_enumerated() {
        let Some(buffer) = &ch.buffer else { continue };
        buffers.extend([buffer.sender, buffer.receiver]);
        claims
            .entry(buffer.region)
            .or_default()
            .push(Claim::Buffer(id));
    }
    for (id, m) in env.mappings.iter_enumerated() {
        if !buffers.contains(&id) {
            claims.entry(m.region).or_default().push(Claim::Mapping(id));
        }
    }
    for (region, claims) in claims {
        let channels: BTreeSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                Claim::Buffer(ch) => Some(env.chans[*ch].name.as_str()),
                Claim::Mapping(_) => None,
            })
            .collect();
        let mapping_pds: BTreeSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                Claim::Mapping(m) => Some(env.pds[env.mappings[*m].pd].name.as_str()),
                Claim::Buffer(_) => None,
            })
            .collect();
        let at = |claim: &Claim| -> (Range<usize>, &Path) {
            match claim {
                Claim::Buffer(ch) => (env.chans[*ch].span.clone(), Path::new(&env.file)),
                Claim::Mapping(m) => {
                    let m = &env.mappings[*m];
                    (m.span.clone(), &env.pds[m.pd].fi)
                }
            }
        };
        let region = &env.mrs[region].name;
        if !channels.is_empty() && !mapping_pds.is_empty() {
            let (span, file) = at(claims.last().expect("a region with no claim is not listed"));
            errors.push(Diagnostic::at(
                format!(
                    "memory region '{region}' backs channel(s) {channels:?} and is also explicitly mapped by PD(s) {mapping_pds:?}: a channel buffer region cannot also be explicitly mapped"
                ),
                span,
                file,
            ));
        }
        if channels.len() > 1 {
            let last = claims.iter().rev().find(|c| matches!(c, Claim::Buffer(_)));
            let (span, file) = at(last.expect("a region with channels has a buffer claim"));
            errors.push(Diagnostic::at(
                format!("memory region '{region}' backs more than one channel: {channels:?}"),
                span,
                file,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rast::env::built;

    fn errors(fis: &str, programs: &[(&str, &str)]) -> String {
        built(fis, programs).expect_err("rejected").to_string()
    }

    #[test]
    fn no_struct_contains_itself() {
        let e = errors("struct A { b: B; }\nstruct B { a: A[2]; }", &[]);
        assert!(e.contains("recursive struct: A → B → A"), "{e}");
        let e = errors("struct S { s: S; }", &[]);
        assert!(e.contains("recursive struct: S → S"), "{e}");
    }

    #[test]
    fn a_buffer_region_backs_one_channel_and_is_not_mapped() {
        let fis = "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\n\
                   Chan c = a <-> b via ring;";
        let e = errors(fis, &[("a", "Mapping m(ring, \"rw\");")]);
        assert!(
            e.contains(
                "memory region 'ring' backs channel(s) {\"c\"} and is also explicitly mapped"
            ),
            "{e}"
        );
        let e = errors(&format!("{fis}\nChan d = a <-> b via ring;"), &[]);
        assert!(
            e.contains("memory region 'ring' backs more than one channel"),
            "{e}"
        );
    }

    /// Each rule a region breaks is reported, at the claim that breaks it:
    /// the extra channel in the `.fis`, the mapping in its `.fi`.
    #[test]
    fn a_region_breaking_both_rules_is_reported_twice() {
        let fis = "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\n\
                   Chan c = a <-> b via ring;\nChan d = a <-> b via ring;";
        let errors = built(fis, &[("a", "Mapping m(ring, \"rw\");")]).expect_err("rejected");
        let at = |text: &str| {
            let d = errors
                .0
                .iter()
                .find(|d| d.message().contains(text))
                .unwrap_or_else(|| panic!("no `{text}` in {errors}"));
            (d.filename().map(str::to_string), d.span().start)
        };
        let (file, _) = at("is also explicitly mapped");
        assert_eq!(file.as_deref(), Some("a.fi"));
        let (file, start) = at("backs more than one channel: {\"c\", \"d\"}");
        assert_eq!(file.as_deref(), Some("test.fis"));
        assert_eq!(start, fis.find("Chan d").unwrap());
    }

    #[test]
    fn a_mapped_region_may_be_mapped_by_several_pds() {
        assert!(built(
            "MemoryRegion buf(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);",
            &[
                ("a", "Mapping m(buf, \"rw\");"),
                ("b", "Mapping m(buf, \"r\");")
            ],
        )
        .is_ok());
    }
}
