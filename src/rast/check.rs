//! The system's own rules, beyond every name resolving: an IRQ belongs to
//! one PD; a channel joins two distinct PDs, a sync one from the lower
//! priority to the higher, its payload a struct or a scalar; a struct's
//! fields are distinct and it never contains itself; a channel's buffer
//! region backs that channel alone and is not also mapped.
//!
//! The checks read the AST, for the positions they report at, and look
//! names up through the tree's `Names`; a name that resolves to nothing is
//! skipped here and reported where it is resolved.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use crate::ast::{
    ChannelDecl, ChannelKind, Fiducia, MappingDecl, ProtectionDomainDecl, StructDecl, Type,
};
use crate::error::Diagnostic;

use super::id::Idx;
use super::tree::{index, Names};

/// Run every rule over `fiducia`.
pub(super) fn check(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    irqs(fiducia, errors);
    channels(fiducia, names, errors);
    structs(fiducia, names, errors);
    regions(fiducia, names, errors);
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

/// Every struct's fields are distinct, and no struct contains itself. A
/// system struct's field types look in the system only; a program's in its
/// own structs first.
fn structs(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    let system = &fiducia.system;
    let in_system = |name: &str| {
        names
            .structs
            .get(name)
            .map(|&id: &super::StructId| &system.structs[id.index()])
    };
    for s in &system.structs {
        structure(s, &in_system, &system.filename, errors);
    }
    let pds = fiducia.system.protection_domains.iter();
    for (pd, program) in pds.zip(&fiducia.programs) {
        let local = index::<super::LocalStructId>(program.structs.iter().map(|s| s.name.as_str()));
        let in_program = |name: &str| {
            local
                .get(name)
                .map(|&id| &program.structs[id.index()])
                .or_else(|| in_system(name))
        };
        for s in &program.structs {
            structure(s, &in_program, &pd.file(), errors);
        }
    }
}

/// One struct: distinct field names, and following struct-typed fields from
/// `s` never returns to `s`.
fn structure<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let mut seen = HashSet::new();
    for f in &s.fields {
        if !seen.insert(f.name.as_str()) {
            errors.push(Diagnostic::at(
                format!("struct '{}': duplicate field '{}'", s.name, f.name),
                f.span.clone(),
                file.to_owned(),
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
            file.to_owned(),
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
enum Claim<'s> {
    /// The buffer of a channel.
    Buffer(&'s ChannelDecl, &'s str),
    /// A PD's explicit mapping.
    Mapping(&'s str, &'s MappingDecl, &'s str),
}

/// A channel's buffer region backs that channel alone and is not also
/// mapped explicitly; reported at the region's last claim. A region only
/// mapped may be mapped by several PDs.
fn regions(fiducia: &Fiducia, names: &Names<'_>, errors: &mut Vec<Diagnostic>) {
    let system = &fiducia.system;
    let mut claims: HashMap<&str, Vec<Claim<'_>>> = HashMap::new();
    for ch in &system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        if names.mrs.contains_key(buffer.region.as_str()) {
            claims
                .entry(buffer.region.as_str())
                .or_default()
                .push(Claim::Buffer(ch, &system.filename));
        }
    }
    let files: Vec<String> = fiducia
        .system
        .protection_domains
        .iter()
        .map(ProtectionDomainDecl::file)
        .collect();
    let pds = fiducia.system.protection_domains.iter();
    for ((pd, file), program) in pds.zip(&files).zip(&fiducia.programs) {
        for m in &program.mappings {
            if names.mrs.contains_key(m.mem_region.as_str()) {
                claims
                    .entry(m.mem_region.as_str())
                    .or_default()
                    .push(Claim::Mapping(&pd.name, m, file));
            }
        }
    }
    for (region, claims) in claims {
        let channels: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                Claim::Buffer(ch, _) => Some(ch.name.as_str()),
                Claim::Mapping(..) => None,
            })
            .collect();
        let mapping_pds: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                Claim::Mapping(pd, ..) => Some(*pd),
                Claim::Buffer(..) => None,
            })
            .collect();
        let (span, file) = match claims.last().expect("a region with no claim is not listed") {
            Claim::Buffer(ch, file) => (ch.span.clone(), *file),
            Claim::Mapping(_, m, file) => (m.span.clone(), *file),
        };
        if !channels.is_empty() && !mapping_pds.is_empty() {
            errors.push(Diagnostic::at(
                format!(
                    "memory region '{region}' backs channel(s) {channels:?} and is also explicitly mapped by PD(s) {mapping_pds:?}: a channel buffer region cannot also be explicitly mapped"
                ),
                span,
                file.to_owned(),
            ));
        } else if channels.len() > 1 {
            errors.push(Diagnostic::at(
                format!("memory region '{region}' backs more than one channel: {channels:?}"),
                span,
                file.to_owned(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::rast::tree::built;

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
        let e = errors(
            "ProtectionDomain p(100);",
            &[("p", "struct L { m: M; }\nstruct M { l: L; }")],
        );
        assert!(e.contains("recursive struct: L → M → L"), "{e}");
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
