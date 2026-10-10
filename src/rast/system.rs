//! The `.fis` declarations, resolved: memory regions, protection domains,
//! channels, structs, consts and the `System =` composition.
//!
//! A channel names its endpoint PDs and its buffer's region by id, and each
//! endpoint carries the vaddr the buffer is mapped at in that PD, read from
//! the layout pass.

use std::collections::HashMap;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, Address, ChannelKind, PageSize, SecurityLabel, Type};
use crate::error::Diagnostic;
use crate::pass::layout::VaddrLayout;

use super::expr::{lower, Scope};
#[cfg(test)]
use super::id::{ChanId, ConstId, StructId};
use super::id::{IdVec, LocalStructId, MappingId, MrId, PdId, ProgId};
use super::tree::{type_ref, Names};
use super::{Callee, Expr, Rast, TypeRef, VarRef};

/// A shared memory region.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegion {
    /// Its name.
    pub name: String,
    /// Security label.
    pub label: SecurityLabel,
    /// Size in bytes.
    pub size: Address,
    /// Page size.
    pub page_size: PageSize,
    /// Fixed physical address, if any.
    pub phys_addr: Option<Address>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Pd {
    /// Its name.
    pub name: String,
    /// Scheduling priority.
    pub priority: u8,
    /// The IRQ it handles, if any.
    pub irq: Option<u16>,
    /// Scheduling budget.
    pub budget: u32,
    /// Scheduling period.
    pub period: u32,
    /// The program implementing it, if a `.fi` does.
    pub program: Option<ProgId>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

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

/// A system const. Its value is folded in `tast`.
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
    layout: &VaddrLayout<'s>,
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
        programs: IdVec::new(),
        modules: IdVec::new(),
    };
    for mr in &system.memory_regions {
        rast.mrs.push(MemoryRegion {
            name: mr.name.clone(),
            label: mr.security_label,
            size: mr.size,
            page_size: mr.page_size,
            phys_addr: mr.phys_addr,
            span: mr.span.clone(),
        });
    }
    for pd in &system.protection_domains {
        rast.pds.push(Pd {
            name: pd.name.clone(),
            priority: pd.priority,
            irq: pd.irq,
            budget: pd.budget,
            period: pd.period,
            program: None,
            span: pd.span.clone(),
        });
    }
    for s in &system.structs {
        match structure(s, names, None) {
            Ok(s) => {
                rast.structs.push(s);
            }
            Err(message) => errors.push(Diagnostic::at(message, s.span.clone(), file.to_owned())),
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
    for ch in &system.channels {
        match channel(ch, names, layout) {
            Ok(ch) => {
                rast.chans.push(ch);
            }
            Err(message) => errors.push(Diagnostic::at(message, ch.span.clone(), file.to_owned())),
        }
    }
    if let Some(decl) = &system.system {
        let pds: Result<Vec<_>, _> = decl.pds.iter().map(|(name, _)| pd(name, names)).collect();
        match pds {
            Ok(pds) => {
                rast.composition = Some(Composition {
                    pds,
                    span: decl.span.clone(),
                });
            }
            Err(message) => {
                errors.push(Diagnostic::at(message, decl.span.clone(), file.to_owned()));
            }
        }
    }
    rast
}

/// A struct, system (`local` is `None`) or program-local.
pub(super) fn structure(
    s: &ast::StructDecl,
    names: &Names<'_>,
    local: Option<&HashMap<&str, LocalStructId>>,
) -> Result<Struct, String> {
    let fields = s
        .fields
        .iter()
        .map(|f| {
            Ok(Field {
                name: f.name.clone(),
                ty: type_ref(&f.ty, names, local)?,
                span: f.span.clone(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Struct {
        name: s.name.clone(),
        fields,
        span: s.span.clone(),
    })
}

fn channel(
    ch: &ast::ChannelDecl,
    names: &Names<'_>,
    layout: &VaddrLayout<'_>,
) -> Result<Channel, String> {
    let sender = pd(&ch.sender, names)?;
    let receiver = pd(&ch.receiver, names)?;
    let buffer = match &ch.buffer {
        None => None,
        Some(b) => Some(Buffer {
            region: *names
                .mrs
                .get(b.region.as_str())
                .ok_or_else(|| format!("memory region '{}' is not declared", b.region))?,
            payload: b
                .payload
                .as_ref()
                .map(|t| type_ref(t, names, None))
                .transpose()?,
        }),
    };
    let vaddr = |pd: &str| {
        let region = ch.buffer.as_ref()?.region.as_str();
        layout.buffer_vaddrs.get(&(pd, region)).copied()
    };
    Ok(Channel {
        name: ch.name.clone(),
        kind: ch.kind,
        sender: ChannelEnd {
            pd: sender,
            vaddr: vaddr(&ch.sender),
        },
        receiver: ChannelEnd {
            pd: receiver,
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
