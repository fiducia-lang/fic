//! `rast`'s validation rules: what the system must satisfy beyond every
//! name resolving. Each rule on one declaration is called by
//! `system.rs`'s walk as that declaration resolves: an IRQ belongs to one
//! PD; a struct's fields are distinct; a channel joins two distinct PDs, a
//! sync one from the lower priority to the higher, its payload a struct or
//! a scalar. The two rules over a whole set run once each, over the arena,
//! when the set is complete: no struct contains itself, once the structs
//! resolve; a channel's buffer region backs that channel alone and is not
//! also mapped, once every program's mappings are in.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use crate::ast::{self, ChannelKind, ProtectionDomainDecl};
use crate::base::{Buffer, ChanId, MappingId, MrId, StructId, TypeRef};
use crate::error::Diagnostic;

use super::env::Env;
use super::system::Fault;
use super::Channel;

/// A hardware interrupt is claimed by at most one protection domain,
/// `owners` holding the PDs walked so far; reported at the later claim.
pub(super) fn irq<'s>(
    pd: &'s ProtectionDomainDecl,
    owners: &mut HashMap<u16, &'s str>,
) -> Vec<Fault> {
    let Some(irq) = pd.irq else {
        return Vec::new();
    };
    match owners.entry(irq) {
        Entry::Occupied(first) => vec![(
            format!(
                "protection domain '{}': IRQ {irq} is already claimed by protection domain '{}'",
                pd.name,
                first.get()
            ),
            pd.span.clone(),
        )],
        Entry::Vacant(slot) => {
            slot.insert(&pd.name);
            Vec::new()
        }
    }
}

/// A struct's fields are distinct; each repeat reported at the field.
pub(super) fn distinct_fields(s: &ast::StructDecl) -> Vec<Fault> {
    let mut seen = HashSet::new();
    s.fields
        .iter()
        .filter(|f| !seen.insert(f.name.as_str()))
        .map(|f| {
            let message = format!("struct '{}': duplicate field '{}'", s.name, f.name);
            (message, f.span.clone())
        })
        .collect()
}

/// A channel joins two distinct PDs, a sync one runs from the lower
/// priority to the higher, and a buffer's payload is a struct or a scalar.
/// A ring's `by` file is a `.pnk`, the same one for every channel before
/// it in `env`.
pub(super) fn channel(ch: &ast::ChannelDecl, chan: &Channel, env: &Env) -> Vec<Fault> {
    let mut faults = Vec::new();
    let (sender, receiver) = (&env.pds[chan.sender.pd], &env.pds[chan.receiver.pd]);
    if chan.sender.pd == chan.receiver.pd {
        faults.push((
            format!(
                "channel '{}': sender and receiver are both '{}' — a channel connects two distinct protection domains",
                ch.name, sender.name
            ),
            ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
        ));
    }
    if ch.kind == ChannelKind::SyncUni && sender.priority >= receiver.priority {
        faults.push((
            format!(
                "sync channel '{}': sender '{}' (priority {}) must have strictly lower priority than receiver '{}' (priority {}) — seL4 protected procedure calls go low-to-high",
                ch.name, sender.name, sender.priority, receiver.name, receiver.priority
            ),
            ch.sender_offset..ch.sender_offset + ch.sender.len(),
        ));
    }
    if let Some(Buffer {
        payload: TypeRef::Array { .. },
        ..
    }) = &chan.buffer
    {
        faults.push((
            format!(
                "channel '{}': buffer payload must be a struct or a scalar, not an array",
                ch.name
            ),
            ch.span.clone(),
        ));
    }
    if let Some(by) = chan.buffer.as_ref().and_then(|b| b.by.as_ref()) {
        if by.extension().is_none_or(|e| e != "pnk") {
            faults.push((
                format!(
                    "channel '{}': by \"{}\": a ring is worked by a Pancake file (`.pnk`)",
                    ch.name,
                    by.display()
                ),
                ch.span.clone(),
            ));
        }
        let other = env
            .chans
            .iter()
            .find_map(|c| Some((c, c.buffer.as_ref()?.by.as_ref()?)));
        if let Some((first, file)) = other.filter(|(_, file)| *file != by) {
            faults.push((
                format!(
                    "channel '{}': by \"{}\", but channel '{}' is by \"{}\": one file works every Pancake ring of a system",
                    ch.name,
                    by.display(),
                    first.name,
                    file.display()
                ),
                ch.span.clone(),
            ));
        }
    }
    faults
}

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

/// Each region's claims: the channels its buffer backs, then the
/// explicit mappings of it, in arena order.
fn claims(env: &Env) -> BTreeMap<MrId, Vec<Claim>> {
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
    claims
}

/// Where `claim` is written: its span and its file.
fn at<'e>(env: &'e Env, claim: &Claim) -> (Range<usize>, &'e Path) {
    match claim {
        Claim::Buffer(ch) => (env.chans[*ch].span.clone(), Path::new(&env.file)),
        Claim::Mapping(m) => {
            let m = &env.mappings[*m];
            (m.span.clone(), &env.pds[m.pd].fi)
        }
    }
}

/// The channels a region's buffer backs, by name, in order.
fn channels<'e>(env: &'e Env, claims: &[Claim]) -> BTreeSet<&'e str> {
    claims
        .iter()
        .filter_map(|c| match c {
            Claim::Buffer(ch) => Some(env.chans[*ch].name.as_str()),
            Claim::Mapping(_) => None,
        })
        .collect()
}

/// A channel's buffer region backs that channel alone; reported at its
/// last channel, the channels named in order. A system rule.
pub(super) fn shared_buffers(env: &Env, errors: &mut Vec<Diagnostic>) {
    for (region, claims) in claims(env) {
        let channels = channels(env, &claims);
        if channels.len() > 1 {
            let last = claims.iter().rev().find(|c| matches!(c, Claim::Buffer(_)));
            let (span, file) = at(
                env,
                last.expect("a region with channels has a buffer claim"),
            );
            let region = &env.mrs[region].name;
            errors.push(Diagnostic::at(
                format!("memory region '{region}' backs more than one channel: {channels:?}"),
                span,
                file,
            ));
        }
    }
}

/// A channel's buffer region is not also mapped explicitly; reported at
/// its last claim, the channels and PDs named in order. A region only
/// mapped may be mapped by several PDs. A program rule: it needs the
/// programs' mappings.
pub(super) fn mapped_buffers(env: &Env, errors: &mut Vec<Diagnostic>) {
    for (region, claims) in claims(env) {
        let channels = channels(env, &claims);
        let mapping_pds: BTreeSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                Claim::Mapping(m) => Some(env.pds[env.mappings[*m].pd].name.as_str()),
                Claim::Buffer(_) => None,
            })
            .collect();
        if !channels.is_empty() && !mapping_pds.is_empty() {
            let (span, file) = at(
                env,
                claims.last().expect("a region with no claim is not listed"),
            );
            let region = &env.mrs[region].name;
            errors.push(Diagnostic::at(
                format!(
                    "memory region '{region}' backs channel(s) {channels:?} and is also explicitly mapped by PD(s) {mapping_pds:?}: a channel buffer region cannot also be explicitly mapped"
                ),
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
             Chan c = a --> b via ring<uint8[4]>;",
            &[],
        );
        assert!(
            e.contains("channel 'c': buffer payload must be a struct or a scalar, not an array"),
            "{e}"
        );
    }

    #[test]
    fn one_pancake_file_works_every_ring_it_works() {
        let fis = |first: &str, second: &str| {
            format!(
                "MemoryRegion q1(0x1000);
                 MemoryRegion q2(0x1000);
                 ProtectionDomain a(1);
                 ProtectionDomain b(2);
                 Chan c = a --> b via q1<uint8, 4> by \"{first}\";
                 Chan d = b --> a via q2<uint8, 4> by \"{second}\";"
            )
        };
        let programs = [("a", ""), ("b", "")];
        assert!(built(&fis("ring.pnk", "ring.pnk"), &programs).is_ok());
        let e = errors(&fis("ring.pnk", "other.pnk"), &programs);
        assert!(
            e.contains("channel 'd': by \"other.pnk\", but channel 'c' is by \"ring.pnk\": one file works every Pancake ring of a system"),
            "{e}"
        );
        let e = errors(&fis("ring.c", "ring.c"), &programs);
        assert!(
            e.contains("channel 'c': by \"ring.c\": a ring is worked by a Pancake file (`.pnk`)"),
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
                   Chan c = a --> b via ring<byte>;";
        let e = errors(fis, &[("a", "Mapping m(ring, \"rw\");")]);
        assert!(
            e.contains(
                "memory region 'ring' backs channel(s) {\"c\"} and is also explicitly mapped"
            ),
            "{e}"
        );
        let e = errors(&format!("{fis}\nChan d = a --> b via ring<byte>;"), &[]);
        assert!(
            e.contains("memory region 'ring' backs more than one channel"),
            "{e}"
        );
    }

    /// The region rules report by stage, each at the claim that breaks
    /// it: a buffer region backing two channels is the system's fault, at
    /// the second channel, reported before any program; a buffer region
    /// mapped is the program's, at the mapping.
    #[test]
    fn the_region_rules_report_by_stage() {
        let fis = "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\n\
                   Chan c = a --> b via ring<byte>;";
        let mapped = [("a", "Mapping m(ring, \"rw\");")];
        let shared = format!("{fis}\nChan d = a --> b via ring<byte>;");
        let errors = built(&shared, &mapped).expect_err("rejected");
        assert_eq!(errors.0.len(), 1, "{errors}");
        let d = &errors.0[0];
        assert!(
            d.message()
                .contains("backs more than one channel: {\"c\", \"d\"}"),
            "{errors}"
        );
        assert_eq!(d.filename(), Some("test.fis"));
        assert_eq!(d.span().start, shared.find("Chan d").unwrap());
        let errors = built(fis, &mapped).expect_err("rejected");
        assert_eq!(errors.0.len(), 1, "{errors}");
        let d = &errors.0[0];
        assert!(
            d.message().contains("is also explicitly mapped"),
            "{errors}"
        );
        assert_eq!(d.filename(), Some("a.fi"));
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
