//! The `.fis` declarations, resolved: channels, structs, consts and the
//! `System =` composition. Memory regions and protection domains name
//! nothing, so `Env` holds the AST's own nodes for them.
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries its channel id in that PD, which `ids.rs` allocated. A
//! buffer is declared with its channel, and so are its mappings, one at
//! each end, at the vaddrs `layout.rs` allocated. A mapping is one node
//! whether a program wrote it or a channel's buffer implies it, so
//! [`Mapping`] is declared here, beside the buffer, and `program.rs`
//! builds the written ones into the same arena.

use std::collections::HashMap;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, ChannelKind, Permission, SecurityLabel, Type};
use crate::error::Diagnostic;

use super::expr::{lower, Scope};
use super::id::{ChanId, IdVec, Idx, LocalStructId, MappingId, MrId, PdId};
#[cfg(test)]
use super::id::{ConstId, StructId};
use super::ids::Ids;
use super::layout::Vaddrs;
use super::tree::{type_ref, Names};
use super::{Callee, Env, Expr, TypeRef, VarRef};

/// A channel between two protection domains.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    /// Its name.
    pub name: String,
    /// Synchrony and direction.
    pub kind: ChannelKind,
    /// The sending end.
    pub sender: ChannelEnd,
    /// The receiving end.
    pub receiver: ChannelEnd,
    /// The shared buffer, if the channel has one.
    pub buffer: Option<Buffer>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// One end of a channel.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ChannelEnd {
    /// The protection domain at this end.
    pub pd: PdId,
    /// This end's channel id in that PD: what its `notified(ch)` receives.
    /// Deprecated, with `ids.rs`: Microkit's, not the language's.
    pub id: u32,
}

/// Which endpoint of a channel a protection domain holds (Microkit's
/// word). On a bidirectional channel both endpoints send and receive; the
/// endpoint records which was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Endpoint {
    /// The channel's sending end.
    Sender,
    /// The channel's receiving end.
    Receiver,
}

/// A channel's shared buffer, and its mapping at each end, in
/// [`Env::mappings`](super::Env::mappings).
#[derive(Debug, Clone, Serialize)]
pub struct Buffer {
    /// The memory region backing it.
    pub region: MrId,
    /// The payload type, if declared.
    pub payload: Option<TypeRef>,
    /// Its mapping in the sender's protection domain.
    pub sender: MappingId,
    /// Its mapping in the receiver's protection domain.
    pub receiver: MappingId,
}

impl Buffer {
    /// The permissions of the buffer's mapping at either end: `rw` at both,
    /// the sender writing slots and the receiver clearing each slot's flag
    /// as it reads it. An `r` receiver needs a ring the receive side never
    /// writes.
    pub const PERMS: Permission = Permission::RW;

    /// Its mapping at `end`.
    #[must_use]
    pub fn mapping(&self, end: Endpoint) -> MappingId {
        match end {
            Endpoint::Sender => self.sender,
            Endpoint::Receiver => self.receiver,
        }
    }
}

/// A memory mapping: a region in one protection domain's address space.
#[derive(Debug, Clone, Serialize)]
pub struct Mapping {
    /// The protection domain whose address space it is in.
    pub pd: PdId,
    /// Its name.
    pub name: String,
    /// The region it maps.
    pub region: MrId,
    /// Its virtual address, written or allocated.
    pub vaddr: u64,
    /// Access permissions.
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Security label.
    pub label: SecurityLabel,
    /// Byte span: the mapping's in the `.fi`, a channel buffer's channel's
    /// in the `.fis`.
    pub span: Range<usize>,
}

/// A struct, system or program-local.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A struct field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: TypeRef,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A system const.
#[derive(Debug, Clone, Serialize)]
pub struct Const {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Its value as written, references resolved.
    pub value: Expr,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// `System = pd1 ||| pd2 ...`.
#[derive(Debug, Clone, Serialize)]
pub struct Composition {
    /// The members, in order.
    pub pds: Vec<PdId>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// Build the system half of the tree; `programs` is left empty.
pub(super) fn build<'s>(
    system: &'s ast::System,
    names: &Names<'s>,
    ids: &Ids,
    errors: &mut Vec<Diagnostic>,
) -> (Env, Pending<'s>) {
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
        programs: IdVec::new(),
        mappings: IdVec::new(),
        modules: IdVec::new(),
    };
    for mr in &system.memory_regions {
        env.mrs.push(mr.clone());
    }
    for pd in &system.protection_domains {
        env.pds.push(pd.clone());
    }
    for s in &system.structs {
        match structure(s, names, None) {
            Ok(s) => {
                env.structs.push(s);
            }
            Err(faults) => report(faults, file, errors),
        }
    }
    for c in &system.consts {
        let ty = type_ref(&c.ty, names, None);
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
                errors.push(Diagnostic::at(message, c.span.clone(), file.to_owned()));
            }
            (Ok(_), None) => {}
        }
    }
    let mut buffers = Vec::new();
    for (index, ch) in system.channels.iter().enumerate() {
        // An end with no id overflowed its PD, which `ids.rs` reported.
        let ends = ids.ends.get(&index).copied().unwrap_or_default();
        match channel(ch, names, ends) {
            Ok((chan, buffer)) => {
                let id = env.chans.push(chan);
                if let Some(buffer) = buffer {
                    buffers.push((id, ch, buffer));
                }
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
    (env, buffers)
}

/// A message and the span it is reported at.
pub(super) type Fault = (String, Range<usize>);

/// Report each fault in `file`.
pub(super) fn report(faults: Vec<Fault>, file: &str, errors: &mut Vec<Diagnostic>) {
    for (message, span) in faults {
        errors.push(Diagnostic::at(message, span, file.to_owned()));
    }
}

/// A struct, system (`local` is `None`) or program-local; each field
/// whose type does not resolve is reported at the field.
pub(super) fn structure(
    s: &ast::StructDecl,
    names: &Names<'_>,
    local: Option<&HashMap<&str, LocalStructId>>,
) -> Result<Struct, Vec<Fault>> {
    let fields: Vec<_> = s
        .fields
        .iter()
        .map(|f| {
            let ty = type_ref(&f.ty, names, local).map_err(|m| (m, f.span.clone()))?;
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

/// A channel's buffer, resolved: its region and payload type.
type Unmapped = (MrId, Option<TypeRef>);

/// The channels' buffers, resolved; their mappings join [`Env::mappings`]
/// once every program's own mappings have (see [`buffers`]).
pub(super) type Pending<'s> = Vec<(ChanId, &'s ast::ChannelDecl, Unmapped)>;

/// A channel, its buffer resolved but not yet mapped.
fn channel(
    ch: &ast::ChannelDecl,
    names: &Names<'_>,
    (sender_id, receiver_id): (u32, u32),
) -> Result<(Channel, Option<Unmapped>), Vec<Fault>> {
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
            let payload = b
                .payload
                .as_ref()
                .map(|t| type_ref(t, names, None))
                .transpose()?;
            Ok(Some((region, payload)))
        })()
        .map_err(|m: String| (m, ch.span.clone())),
    };
    let (sender, receiver, buffer) = match (sender, receiver, buffer) {
        (Ok(s), Ok(r), Ok(b)) => (s, r, b),
        (s, r, b) => return Err([s.err(), r.err(), b.err()].into_iter().flatten().collect()),
    };
    let channel = Channel {
        name: ch.name.clone(),
        kind: ch.kind,
        sender: ChannelEnd {
            pd: sender,
            id: sender_id,
        },
        receiver: ChannelEnd {
            pd: receiver,
            id: receiver_id,
        },
        buffer: None,
        span: ch.span.clone(),
    };
    Ok((channel, buffer))
}

/// Map each channel's buffer at its two ends, after every program's own
/// mappings, so a protection domain's mappings list its own first.
pub(super) fn buffers(env: &mut Env, pending: Pending<'_>, vaddrs: &Vaddrs<'_>) {
    for (id, ch, (region, payload)) in pending {
        let decl = &env.mrs[region];
        let mapping = |end: ChannelEnd, pd: &str| Mapping {
            pd: end.pd,
            name: decl.name.clone(),
            region,
            // A buffer with no vaddr failed its layout, which `layout.rs`
            // reported.
            vaddr: vaddrs
                .buffers
                .get(&(pd, decl.name.as_str()))
                .copied()
                .unwrap_or_default(),
            perms: Buffer::PERMS,
            cached: true,
            label: decl.security_label,
            span: ch.span.clone(),
        };
        let chan = &env.chans[id];
        let (sender, receiver) = (
            mapping(chan.sender, &ch.sender),
            mapping(chan.receiver, &ch.receiver),
        );
        let buffer = Buffer {
            region,
            payload,
            sender: env.mappings.push(sender),
            receiver: env.mappings.push(receiver),
        };
        env.chans[id].buffer = Some(buffer);
    }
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
    fn callee(&self, alias: &str, name: &str) -> Result<Callee, String> {
        Err(format!("a constant cannot call '{alias}.{name}'"))
    }
    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.0, None)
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
    use crate::rast::tree::built;
    use crate::rast::{ArrayLen, ExprKind, Idx, StructRef};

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
        let env = built(FIS, &[]).expect("builds").0;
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
        assert_eq!(
            buffer.payload,
            Some(TypeRef::Struct(StructRef::System(StructId::new(0))))
        );
    }

    #[test]
    fn types_and_consts_name_their_declarations() {
        let env = built(FIS, &[]).expect("builds").0;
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
        let env = built(FIS, &[]).expect("builds").0;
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
        .0;
        let ch = &env.chans[ChanId::new(0)];
        assert!(ch.buffer.is_none());
    }
}
