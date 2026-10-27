//! Resolving the `.fis` declarations: channels, structs, consts and the
//! `System =` composition, into the [`Env`]. Memory regions and protection domains name
//! nothing, so `Env` holds the AST's own nodes for them.
//!
//! Each declaration is checked as it resolves: an IRQ belongs to one PD; a
//! struct's fields are distinct; a channel joins two distinct PDs, a sync
//! one from the lower priority to the higher, its payload a struct or a
//! scalar. Once the structs are in, none may contain itself (`check.rs`).
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries its channel id in that PD, which `mkids.rs` allocated. A
//! buffer is declared with its channel, and so are its mappings, one at
//! each end, built into [`Env::mappings`] as the channel is; `vaddr.rs`
//! gives them their vaddrs once every program is resolved. A mapping is one node whether a channel's buffer
//! implies it or a program writes it ([`Mapping`], `base`'s), and
//! `program.rs` adds the written ones to the same arena after.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::ast::{self, ChannelKind, Type};
use crate::base::{
    Buffer, ChannelEnd, Composition, FfnId, IdVec, Idx, Mapping, MappingId, PdId, TypeRef, VarRef,
};
#[cfg(test)]
use crate::base::{ChanId, ConstId, Endpoint, MrId, StructId};
use crate::error::Diagnostic;

use super::check;
use super::env::{type_ref, Names};
use super::expr::{lower, Scope};
use super::mkids::Ids;
use super::{Channel, Const, Env, Field, Struct};

/// Build the system half of the tree; `locals` is left empty.
pub(super) fn resolve_system(
    system: &ast::System,
    names: &Names<'_>,
    ids: &Ids,
    errors: &mut Vec<Diagnostic>,
) -> Env {
    let file = system.filename.as_str();
    let mut env = Env {
        file: file.to_owned(),
        mrs: IdVec::new(),
        pds: IdVec::new(),
        chans: IdVec::new(),
        structs: IdVec::new(),
        consts: IdVec::new(),
        composition: None,
        irq_ids: (0..system.protection_domains.len())
            .map(|pd| ids.irqs.get(&PdId::new(pd)).copied())
            .collect(),
        locals: IdVec::new(),
        mappings: IdVec::new(),
        ffis: IdVec::new(),
    };
    for mr in &system.memory_regions {
        env.mrs.push(mr.clone());
    }
    let mut irqs: HashMap<u16, &str> = HashMap::new();
    for pd in &system.protection_domains {
        if let Some(irq) = pd.irq {
            match irqs.entry(irq) {
                Entry::Occupied(first) => errors.push(Diagnostic::at(
                    format!(
                        "protection domain '{}': IRQ {irq} is already claimed by protection domain '{}'",
                        pd.name,
                        first.get()
                    ),
                    pd.span.clone(),
                    file,
                )),
                Entry::Vacant(slot) => {
                    slot.insert(&pd.name);
                }
            }
        }
        env.pds.push(pd.clone());
    }
    for s in &system.structs {
        report(distinct_fields(s), file, errors);
        match structure(s, names) {
            Ok(s) => {
                env.structs.push(s);
            }
            Err(faults) => report(faults, file, errors),
        }
    }
    // A struct that did not resolve leaves the arena short of its ids.
    if env.structs.len() == system.structs.len() {
        check::recursive_structs(&env, errors);
    }
    for c in &system.consts {
        let ty = type_ref(&c.ty, names);
        let value = lower(&c.value, &ConstScope(names, file), errors);
        match (ty, value) {
            (Ok(ty), Some(value)) => {
                env.consts.push(Const {
                    name: c.name.clone(),
                    ty,
                    value,
                    span: c.span.clone(),
                });
            }
            (Err(message), _) => {
                errors.push(Diagnostic::at(message, c.span.clone(), file));
            }
            (Ok(_), None) => {}
        }
    }
    for (index, ch) in system.channels.iter().enumerate() {
        // An end with no id overflowed its PD, which `mkids.rs` reported.
        let ends = ids.ends.get(&index).copied().unwrap_or_default();
        match channel(ch, names, ends, &mut env) {
            Ok(chan) => {
                report(channel_rules(ch, &chan, &env), file, errors);
                env.chans.push(chan);
            }
            Err(faults) => report(faults, file, errors),
        }
    }
    if let Some(decl) = &system.system {
        let pds: Vec<_> = decl
            .pds
            .iter()
            .map(|(name, offset)| pd(name, names).map_err(|m| (m, *offset..offset + name.len())))
            .collect();
        if pds.iter().all(Result::is_ok) {
            env.composition = Some(Composition {
                pds: pds.into_iter().flatten().collect(),
                span: decl.span.clone(),
            });
        } else {
            report(
                pds.into_iter().filter_map(Result::err).collect(),
                file,
                errors,
            );
        }
    }
    env
}

/// A message and the span it is reported at.
pub(super) type Fault = (String, Range<usize>);

/// Report each fault in `file`.
fn report(faults: Vec<Fault>, file: &str, errors: &mut Vec<Diagnostic>) {
    for (message, span) in faults {
        errors.push(Diagnostic::at(message, span, file));
    }
}

/// A struct; each field whose type does not resolve is reported at the
/// field.
fn structure(s: &ast::StructDecl, names: &Names<'_>) -> Result<Struct, Vec<Fault>> {
    let fields: Vec<_> = s
        .fields
        .iter()
        .map(|f| {
            let ty = type_ref(&f.ty, names).map_err(|m| (m, f.span.clone()))?;
            Ok(Field {
                name: f.name.clone(),
                ty,
                span: f.span.clone(),
            })
        })
        .collect();
    if fields.iter().any(Result::is_err) {
        return Err(fields.into_iter().filter_map(Result::err).collect());
    }
    let fields = fields.into_iter().flatten().collect();
    Ok(Struct {
        name: s.name.clone(),
        fields,
        span: s.span.clone(),
    })
}

/// A struct's fields are distinct; each repeat reported at the field.
fn distinct_fields(s: &ast::StructDecl) -> Vec<Fault> {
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
fn channel_rules(ch: &ast::ChannelDecl, chan: &Channel, env: &Env) -> Vec<Fault> {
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
        payload: Some(TypeRef::Array { .. }),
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
    faults
}

/// A channel, its ends resolved and its buffer, if it has one, mapped at
/// both ends into `env.mappings`.
fn channel(
    ch: &ast::ChannelDecl,
    names: &Names<'_>,
    (sender_id, receiver_id): (u32, u32),
    env: &mut Env,
) -> Result<Channel, Vec<Fault>> {
    let end =
        |name: &str, offset: usize| pd(name, names).map_err(|m| (m, offset..offset + name.len()));
    let sender = end(&ch.sender, ch.sender_offset);
    let receiver = end(&ch.receiver, ch.receiver_offset);
    let buffer = match &ch.buffer {
        None => Ok(None),
        Some(b) => (|| {
            let region = *names
                .mrs
                .get(b.region.as_str())
                .ok_or_else(|| format!("memory region '{}' is not declared", b.region))?;
            let payload = b.payload.as_ref().map(|t| type_ref(t, names)).transpose()?;
            Ok(Some((region, payload)))
        })()
        .map_err(|m: String| (m, ch.span.clone())),
    };
    let (sender, receiver, buffer) = match (sender, receiver, buffer) {
        (Ok(s), Ok(r), Ok(b)) => (s, r, b),
        (s, r, b) => return Err([s.err(), r.err(), b.err()].into_iter().flatten().collect()),
    };
    let sender = ChannelEnd {
        pd: sender,
        id: sender_id,
    };
    let receiver = ChannelEnd {
        pd: receiver,
        id: receiver_id,
    };
    let buffer = buffer.map(|(region, payload)| {
        let decl = &env.mrs[region];
        let mapping = |end: ChannelEnd| Mapping {
            pd: end.pd,
            name: decl.name.clone(),
            region,
            // Allocated once every program is resolved (`vaddr.rs`).
            vaddr: 0,
            pinned: false,
            perms: Buffer::PERMS,
            cached: true,
            label: decl.security_label,
            paddr_read: false,
            span: ch.span.clone(),
        };
        let (at_sender, at_receiver) = (mapping(sender), mapping(receiver));
        Buffer {
            region,
            payload,
            sender: env.mappings.push(at_sender),
            receiver: env.mappings.push(at_receiver),
        }
    });
    Ok(Channel {
        name: ch.name.clone(),
        kind: ch.kind,
        sender,
        receiver,
        buffer,
        span: ch.span.clone(),
    })
}

fn pd(name: &str, names: &Names<'_>) -> Result<PdId, String> {
    names
        .pds
        .get(name)
        .copied()
        .ok_or_else(|| format!("protection domain '{name}' is not declared"))
}

/// A const's value sees the system consts and nothing else.
struct ConstScope<'a, 's>(&'a Names<'s>, &'a str);

impl Scope for ConstScope<'_, '_> {
    fn var(&self, name: &str) -> Option<VarRef> {
        self.0.consts.get(name).map(|&c| VarRef::Const(c))
    }
    fn mapping(&self, _: &str) -> Option<MappingId> {
        None
    }
    fn callee(&self, alias: &str, name: &str) -> Result<FfnId, String> {
        Err(format!("a constant cannot call '{alias}.{name}'"))
    }
    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.0)
    }
    fn file(&self) -> &str {
        self.1
    }
    fn context(&self) -> &'static str {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{ArrayLen, Idx};
    use crate::rast::env::built;
    use crate::rast::ExprKind;

    fn errors(fis: &str, programs: &[(&str, &str)]) -> String {
        built(fis, programs).expect_err("rejected").to_string()
    }

    const FIS: &str = "struct Slot { seq: uint16; data: byte[N]; }
        const N: int = 4;
        const M: int = N * 2;
        MemoryRegion ring(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);
        Chan c = a --> b via ring<Slot>;
        System = a ||| b;";

    #[test]
    fn a_buffer_is_mapped_at_each_end() {
        let env = built(FIS, &[]).expect("builds").0.env;
        let ch = &env.chans[ChanId::new(0)];
        assert_eq!((ch.sender.pd, ch.receiver.pd), (PdId::new(0), PdId::new(1)));
        let buffer = ch.buffer.as_ref().expect("buffered");
        assert_eq!(buffer.region, MrId::new(0));
        for (end, pd) in [(Endpoint::Sender, 0), (Endpoint::Receiver, 1)] {
            let m = &env.mappings[buffer.mapping(end)];
            assert_eq!((m.name.as_str(), m.region), ("ring", MrId::new(0)));
            assert_eq!(
                (m.pd, m.perms, m.cached),
                (PdId::new(pd), Buffer::PERMS, true)
            );
            assert_ne!(m.vaddr, 0);
        }
        assert_eq!(buffer.payload, Some(TypeRef::Struct(StructId::new(0))));
    }

    #[test]
    fn types_and_consts_name_their_declarations() {
        let env = built(FIS, &[]).expect("builds").0.env;
        let data = &env.structs[StructId::new(0)].fields[1];
        assert!(matches!(
            data.ty,
            TypeRef::Array { len: ArrayLen::Const(c), .. } if c == ConstId::new(0)
        ));
        let ExprKind::Binary { lhs, .. } = &env.consts[ConstId::new(1)].value.kind else {
            panic!("M is N * 2");
        };
        assert!(matches!(lhs.kind, ExprKind::Var(VarRef::Const(c)) if c == ConstId::new(0)));
    }

    #[test]
    fn composition_lists_its_pds() {
        let env = built(FIS, &[]).expect("builds").0.env;
        let composition = env.composition.expect("written");
        assert_eq!(composition.pds, vec![PdId::new(0), PdId::new(1)]);
    }

    #[test]
    fn an_undeclared_name_is_reported_where_it_is_written() {
        let fis = "struct S { a: Ghost; b: Phantom[2]; }
            MemoryRegion ring(0x1000);
            ProtectionDomain a(1);
            Chan c = a --> nobody;
            Chan d = ghost --> a via nowhere<S>;
            System = a ||| missing;";
        let err = built(fis, &[]).expect_err("rejected");
        let at: Vec<(&str, &str)> = err
            .0
            .iter()
            .map(|d| (d.message(), fis[d.span().start..].trim_start()))
            .collect();
        for (message, written) in [
            ("struct 'Ghost' is not declared", "a: Ghost"),
            ("struct 'Phantom' is not declared", "b: Phantom"),
            ("protection domain 'nobody' is not declared", "nobody"),
            ("protection domain 'ghost' is not declared", "ghost"),
            ("memory region 'nowhere' is not declared", "Chan d"),
            ("protection domain 'missing' is not declared", "missing"),
        ] {
            assert!(
                at.iter()
                    .any(|(m, s)| m.contains(message) && s.starts_with(written)),
                "`{message}` not at `{written}` in {at:#?}"
            );
        }
    }

    #[test]
    fn an_unbuffered_channel_maps_nothing() {
        let env = built(
            "ProtectionDomain a(1); ProtectionDomain b(2); Chan c = a <-> b;",
            &[],
        )
        .expect("builds")
        .0
        .env;
        let ch = &env.chans[ChanId::new(0)];
        assert!(ch.buffer.is_none());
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
}
