//! The `.fis` declarations, resolved: channels, structs, consts and the
//! `System =` composition. Memory regions and protection domains name
//! nothing, so `Rast` holds the AST's own nodes for them.
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries its channel id in that PD, which `ids.rs` allocated,
//! and the vaddr the buffer is mapped at there, which `layout.rs` did.

use std::collections::HashMap;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, ChannelKind, Permission, Type};
use crate::error::Diagnostic;

use super::expr::{lower, Scope};
#[cfg(test)]
use super::id::{ChanId, ConstId, StructId};
use super::id::{IdVec, Idx, LocalStructId, MappingId, MrId, PdId};
use super::ids::Ids;
use super::layout::Vaddrs;
use super::tree::{type_ref, Names};
use super::{Callee, Expr, Rast, TypeRef, VarRef};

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
    /// Where the buffer is mapped in that PD; `None` without a buffer.
    pub vaddr: Option<u64>,
}

/// A channel's shared buffer.
#[derive(Debug, Clone, Serialize)]
pub struct Buffer {
    /// The memory region backing it.
    pub region: MrId,
    /// The payload type, if declared.
    pub payload: Option<TypeRef>,
}

impl Buffer {
    /// The permissions of the buffer's mapping at either end: `rw` at both,
    /// the sender writing slots and the receiver clearing each slot's flag
    /// as it reads it. An `r` receiver needs a ring the receive side never
    /// writes.
    pub const PERMS: Permission = Permission::RW;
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
    vaddrs: &Vaddrs<'s>,
    ids: &Ids,
    errors: &mut Vec<Diagnostic>,
) -> Rast {
    let file = system.filename.as_str();
    let mut rast = Rast {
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
        modules: IdVec::new(),
    };
    for mr in &system.memory_regions {
        rast.mrs.push(mr.clone());
    }
    for pd in &system.protection_domains {
        rast.pds.push(pd.clone());
    }
    for s in &system.structs {
        match structure(s, names, None) {
            Ok(s) => {
                rast.structs.push(s);
            }
            Err(faults) => report(faults, file, errors),
        }
    }
    for c in &system.consts {
        let ty = type_ref(&c.ty, names, None);
        let value = lower(&c.value, &ConstScope(names, file), errors);
        match (ty, value) {
            (Ok(ty), Some(value)) => {
                rast.consts.push(Const {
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
    for (index, ch) in system.channels.iter().enumerate() {
        // An end with no id overflowed its PD, which `ids.rs` reported.
        let ends = ids.ends.get(&index).copied().unwrap_or_default();
        match channel(ch, names, vaddrs, ends) {
            Ok(ch) => {
                rast.chans.push(ch);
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
            rast.composition = Some(Composition {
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
    rast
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

fn channel(
    ch: &ast::ChannelDecl,
    names: &Names<'_>,
    vaddrs: &Vaddrs<'_>,
    (sender_id, receiver_id): (u32, u32),
) -> Result<Channel, Vec<Fault>> {
    let end =
        |name: &str, offset: usize| pd(name, names).map_err(|m| (m, offset..offset + name.len()));
    let sender = end(&ch.sender, ch.sender_offset);
    let receiver = end(&ch.receiver, ch.receiver_offset);
    let buffer = match &ch.buffer {
        None => Ok(None),
        Some(b) => (|| {
            Ok(Some(Buffer {
                region: *names
                    .mrs
                    .get(b.region.as_str())
                    .ok_or_else(|| format!("memory region '{}' is not declared", b.region))?,
                payload: b
                    .payload
                    .as_ref()
                    .map(|t| type_ref(t, names, None))
                    .transpose()?,
            }))
        })()
        .map_err(|m: String| (m, ch.span.clone())),
    };
    let (sender, receiver, buffer) = match (sender, receiver, buffer) {
        (Ok(s), Ok(r), Ok(b)) => (s, r, b),
        (s, r, b) => return Err([s.err(), r.err(), b.err()].into_iter().flatten().collect()),
    };
    let vaddr = |pd: &str| {
        let region = ch.buffer.as_ref()?.region.as_str();
        vaddrs.buffers.get(&(pd, region)).copied()
    };
    Ok(Channel {
        name: ch.name.clone(),
        kind: ch.kind,
        sender: ChannelEnd {
            pd: sender,
            id: sender_id,
            vaddr: vaddr(&ch.sender),
        },
        receiver: ChannelEnd {
            pd: receiver,
            id: receiver_id,
            vaddr: vaddr(&ch.receiver),
        },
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
    fn channel_ends_name_their_pds_and_buffer_vaddrs() {
        let rast = built(FIS, &[]).expect("builds").0;
        let ch = &rast.chans[ChanId::new(0)];
        assert_eq!((ch.sender.pd, ch.receiver.pd), (PdId::new(0), PdId::new(1)));
        assert!(ch.sender.vaddr.is_some() && ch.receiver.vaddr.is_some());
        let buffer = ch.buffer.as_ref().expect("buffered");
        assert_eq!(buffer.region, MrId::new(0));
        assert_eq!(
            buffer.payload,
            Some(TypeRef::Struct(StructRef::System(StructId::new(0))))
        );
    }

    #[test]
    fn types_and_consts_name_their_declarations() {
        let rast = built(FIS, &[]).expect("builds").0;
        let data = &rast.structs[StructId::new(0)].fields[1];
        assert!(matches!(
            data.ty,
            TypeRef::Array { len: ArrayLen::Const(c), .. } if c == ConstId::new(0)
        ));
        let ExprKind::Binary { lhs, .. } = &rast.consts[ConstId::new(1)].value.kind else {
            panic!("M is N * 2");
        };
        assert!(matches!(lhs.kind, ExprKind::Var(VarRef::Const(c)) if c == ConstId::new(0)));
    }

    #[test]
    fn composition_lists_its_pds() {
        let rast = built(FIS, &[]).expect("builds").0;
        let composition = rast.composition.expect("written");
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
    fn unbuffered_channel_has_no_vaddrs() {
        let rast = built(
            "ProtectionDomain a(1); ProtectionDomain b(2); Chan c = a <-> b;",
            &[],
        )
        .expect("builds")
        .0;
        let ch = &rast.chans[ChanId::new(0)];
        assert!(ch.buffer.is_none() && ch.sender.vaddr.is_none());
    }
}
