//! The system's own rules, beyond every name resolving: an IRQ belongs to
//! one PD; a channel joins two distinct PDs, a sync one from the lower
//! priority to the higher, its payload a struct or a scalar; a struct's
//! fields are distinct and it never contains itself; a channel's buffer
//! region backs that channel alone and is not also mapped.
//!
//! The checks read the AST, for the positions they report at, and look
//! names up through the tree's `Names`; a name that resolves to nothing is
//! skipped here and reported where it is resolved. The region rule reads
//! the environment's mappings instead, each with its region and its PD.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use crate::ast::{ChannelKind, Fiducia, StructDecl, Type};
use crate::base::{ChanId, Idx, MappingId, MrId, StructId};
use crate::error::Diagnostic;

use super::env::{Env, Names};

/// The rules the data layer needs: its structs lay out.
pub(super) fn data_layer(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    structs(fiducia, names, errors);
}

/// The rules over the whole system, its programs' mappings included:
/// IRQs, channels and regions.
pub(super) fn system(
    fiducia: &Fiducia,
    names: &Names<'_>,
    env: &Env,
    errors: &mut Vec<Diagnostic>,
) {
    irqs(fiducia, errors);
    channels(fiducia, names, errors);
    regions(env, errors);
}

/// A hardware interrupt is claimed by at most one protection domain;
/// reported at the later claim.
fn irqs(fiducia: &Fiducia, errors: &mut Vec<Diagnostic>) {
    let system = &fiducia.system;
    let mut owners: HashMap<u16, &str> = HashMap::new();
    for pd in &system.protection_domains {
        let Some(irq) = pd.irq else { continue };
        match owners.entry(irq) {
            Entry::Occupied(first) => errors.push(Diagnostic::at(
                format!(
                    "protection domain '{}': IRQ {irq} is already claimed by protection domain '{}'",
                    pd.name,
                    first.get()
                ),
                pd.span.clone(),
                system.filename.clone(),
            )),
            Entry::Vacant(slot) => {
                slot.insert(&pd.name);
            }
        }
    }
}

/// A channel joins two distinct PDs, a sync one runs from the lower
/// priority to the higher, and a buffer's payload is a struct or a scalar.
fn channels(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    let system = &fiducia.system;
    let fis = &system.filename;
    let pd = |name: &str| {
        names
            .pds
            .get(name)
            .map(|&id| &system.protection_domains[id.index()])
    };
    for ch in &system.channels {
        if ch.sender == ch.receiver {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': sender and receiver are both '{}' — a channel connects two distinct protection domains",
                    ch.name, ch.sender
                ),
                ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
                fis.clone(),
            ));
        }
        if ch.kind == ChannelKind::SyncUni {
            if let (Some(s), Some(r)) = (pd(&ch.sender), pd(&ch.receiver)) {
                if s.priority >= r.priority {
                    errors.push(Diagnostic::at(
                        format!(
                            "sync channel '{}': sender '{}' (priority {}) must have strictly lower priority than receiver '{}' (priority {}) — seL4 protected procedure calls go low-to-high",
                            ch.name, s.name, s.priority, r.name, r.priority
                        ),
                        ch.sender_offset..ch.sender_offset + ch.sender.len(),
                        fis.clone(),
                    ));
                }
            }
        }
        if let Some(Type::Array { .. }) = ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': buffer payload must be a struct or a scalar, not an array",
                    ch.name
                ),
                ch.span.clone(),
                fis.clone(),
            ));
        }
    }
}

/// Every struct's fields are distinct, and no struct contains itself.
fn structs(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    let system = &fiducia.system;
    let in_system = |name: &str| {
        names
            .structs
            .get(name)
            .map(|&id: &StructId| &system.structs[id.index()])
    };
    for s in &system.structs {
        structure(s, &in_system, Path::new(&system.filename), errors);
    }
}

/// One struct: distinct field names, and following struct-typed fields from
/// `s` never returns to `s`.
fn structure<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    file: &Path,
    errors: &mut Vec<Diagnostic>,
) {
    let mut seen = HashSet::new();
    for f in &s.fields {
        if !seen.insert(f.name.as_str()) {
            errors.push(Diagnostic::at(
                format!("struct '{}': duplicate field '{}'", s.name, f.name),
                f.span.clone(),
                file,
            ));
        }
    }
    if let Some(path) = cycle(s, lookup, &mut Vec::new()) {
        errors.push(Diagnostic::at(
            format!(
                "recursive struct: {} — a struct may not contain itself (directly or indirectly)",
                path.join(" → ")
            ),
            s.span.clone(),
            file,
        ));
    }
}

/// A depth-first walk over struct-typed fields, through arrays: the path
/// (`A → B → A`) the first time a struct on it recurs.
fn cycle<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    visiting: &mut Vec<String>,
) -> Option<Vec<String>> {
    if visiting.iter().any(|v| v == &s.name) {
        let mut path = visiting.clone();
        path.push(s.name.clone());
        return Some(path);
    }
    visiting.push(s.name.clone());
    for f in &s.fields {
        let mut ty = &f.ty;
        while let Type::Array { elem, .. } = ty {
            ty = elem;
        }
        if let Type::Struct(name) = ty {
            if let Some(path) = lookup(name).and_then(|inner| cycle(inner, lookup, visiting)) {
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
fn regions(env: &Env, errors: &mut Vec<Diagnostic>) {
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
    fn an_irq_belongs_to_one_pd() {
        let e = errors(
            "ProtectionDomain a(10, 33);\nProtectionDomain b(20, 33);",
            &[],
        );
        assert!(
            e.contains("protection domain 'b': IRQ 33 is already claimed by protection domain 'a'"),
            "{e}"
        );
    }

    #[test]
    fn a_channel_joins_two_distinct_pds() {
        let e = errors("ProtectionDomain a(10);\nChan c = a <-> a;", &[]);
        assert!(
            e.contains("channel 'c': sender and receiver are both 'a'"),
            "{e}"
        );
    }

    #[test]
    fn a_sync_channel_runs_from_lower_priority_to_higher() {
        let e = errors(
            "ProtectionDomain hi(200);\nProtectionDomain lo(100);\nSync Chan c = hi --> lo;",
            &[],
        );
        assert!(
            e.contains("sync channel 'c': sender 'hi' (priority 200) must have strictly lower priority than receiver 'lo' (priority 100)"),
            "{e}"
        );
        assert!(built(
            "ProtectionDomain lo(100);\nProtectionDomain hi(200);\nSync Chan c = lo --> hi;",
            &[],
        )
        .is_ok());
    }

    #[test]
    fn a_payload_is_not_an_array() {
        let e = errors(
            "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\n\
             Chan c = a <-> b via ring<uint8[4]>;",
            &[],
        );
        assert!(
            e.contains("channel 'c': buffer payload must be a struct or a scalar, not an array"),
            "{e}"
        );
    }

    #[test]
    fn a_struct_s_fields_are_distinct() {
        let e = errors("struct S { a: byte; a: byte; }", &[]);
        assert!(e.contains("struct 'S': duplicate field 'a'"), "{e}");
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
