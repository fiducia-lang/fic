//! Resolving the `.fis` declarations: channels, structs, consts and the
//! `System =` composition, into the [`Env`]. Memory regions and protection domains name
//! nothing, so `Env` holds the AST's own nodes for them.
//!
//! Each declaration is validated as it resolves, by `validation.rs`'s
//! rules; once the structs are in, the walk checks none contains itself.
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries its channel id in that PD, which `mkids.rs` allocated. A
//! buffer is declared with its channel, and so are its mappings, one at
//! each end, built into [`Env::mappings`] as the channel is; `vaddr.rs`
//! gives them their vaddrs once every program is resolved. A mapping is one node whether a channel's buffer
//! implies it or a program writes it ([`Mapping`], `base`'s), and
//! `program.rs` adds the written ones to the same arena after.

use std::collections::HashMap;
use std::ops::Range;

use crate::ast;
use crate::base::{Buffer, ChannelEnd, Composition, Idx, Mapping, PdId};
#[cfg(test)]
use crate::base::{ChanId, ConstId, Endpoint, MrId, StructId, TypeRef, VarRef};
use crate::error::Diagnostic;

use super::env::{array_len, type_ref, Names};
use super::mkids::Ids;
use super::validation;
use super::{Channel, Env};

/// Resolve the system's objects into `env`, which holds the data layer
/// already: its memory regions, protection domains (their IRQ ids),
/// channels and composition, each validated as it resolves.
pub(super) fn resolve_system(
    system: &ast::System,
    names: &Names<'_>,
    ids: &Ids,
    env: &mut Env,
    errors: &mut Vec<Diagnostic>,
) {
    let file = system.filename.as_str();
    // A PD's id is its position, and there are only `PdId::MAX + 1`.
    if let Some(decl) = system.protection_domains.get(PdId::MAX.index() + 1) {
        errors.push(Diagnostic::at(
            format!(
                "protection domain '{}' is one too many: at most {} protection domains",
                decl.name,
                PdId::MAX.index() + 1
            ),
            decl.span.clone(),
            file,
        ));
    }
    env.irq_ids = (0..system.protection_domains.len())
        .map(|pd| ids.irqs.get(&PdId::new(pd)).copied())
        .collect();
    for mr in &system.memory_regions {
        env.mrs.push(mr.clone());
    }
    let mut irqs = HashMap::new();
    for pd in &system.protection_domains {
        report(validation::irq(pd, &mut irqs), file, errors);
        env.pds.push(pd.clone());
    }
    for (index, ch) in system.channels.iter().enumerate() {
        // An end with no id overflowed its PD, which `mkids.rs` reported.
        let ends = ids.ends.get(&index).copied().unwrap_or_default();
        match channel(ch, names, ends, env) {
            Ok(chan) => {
                report(validation::channel(ch, &chan, env), file, errors);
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
}

/// A message and the span it is reported at.
pub(super) type Fault = (String, Range<usize>);

/// Report each fault in `file`.
pub(super) fn report(faults: Vec<Fault>, file: &str, errors: &mut Vec<Diagnostic>) {
    for (message, span) in faults {
        errors.push(Diagnostic::at(message, span, file));
    }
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
            let payload = type_ref(&b.payload, names)?;
            let capacity = b
                .capacity
                .as_ref()
                .map(|n| array_len(n, names))
                .transpose()?;
            Ok(Some((region, payload, capacity)))
        })()
        .map_err(|m: String| (m, ch.span.clone())),
    };
    let payload = ch
        .payload
        .as_ref()
        .map(|t| type_ref(t, names))
        .transpose()
        .map_err(|m| (m, ch.span.clone()));
    let (sender, receiver, buffer, payload) = match (sender, receiver, buffer, payload) {
        (Ok(s), Ok(r), Ok(b), Ok(p)) => (s, r, b, p),
        (s, r, b, p) => {
            return Err([s.err(), r.err(), b.err(), p.err()]
                .into_iter()
                .flatten()
                .collect())
        }
    };
    let sender = ChannelEnd {
        pd: sender,
        id: sender_id,
    };
    let receiver = ChannelEnd {
        pd: receiver,
        id: receiver_id,
    };
    let buffer = buffer.map(|(region, payload, capacity)| {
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
            capacity,
            sender: env.mappings.push(at_sender),
            receiver: env.mappings.push(at_receiver),
            by: ch.buffer.as_ref().and_then(|b| b.by.clone()),
        }
    });
    Ok(Channel {
        name: ch.name.clone(),
        kind: ch.kind,
        sender,
        receiver,
        buffer,
        payload,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{ArrayLen, Idx};
    use crate::rast::env::built;
    use crate::rast::ExprKind;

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
        assert_eq!(buffer.payload, TypeRef::Struct(StructId::new(0)));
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
        // The data layer's faults stop the build before the system's.
        let fis = "struct S { a: Ghost; b: Phantom[2]; }";
        let err = built(fis, &[]).expect_err("rejected");
        let at: Vec<(&str, &str)> = err
            .0
            .iter()
            .map(|d| (d.message(), fis[d.span().start..].trim_start()))
            .collect();
        for (message, written) in [
            ("struct 'Ghost' is not declared", "a: Ghost"),
            ("struct 'Phantom' is not declared", "b: Phantom"),
        ] {
            assert!(
                at.iter()
                    .any(|(m, s)| m.contains(message) && s.starts_with(written)),
                "`{message}` not at `{written}` in {at:#?}"
            );
        }
        let fis = "struct S { a: uint8; }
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
}
