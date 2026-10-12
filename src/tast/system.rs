//! The `.fis` declarations, typed: each channel's payload type, each
//! struct's packed layout, each const's folded value. Memory regions and
//! protection domains carry no type, so `Tast` holds the AST's own nodes.
//!
//! Consts fold in declaration order, a forward reference being an error,
//! with `sizeof` sizing structs on demand against the consts folded so
//! far. Then every struct is laid out with the complete const table,
//! fields packed with no padding; a struct is acyclic by `rast`'s check.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{ChannelKind, PrimitiveType};
use crate::error::Diagnostic;
use crate::eval::fold::{fold_resolved, ConstValue};
use crate::rast::{self, ChanId, ConstId, IdVec, Idx, MrId, PdId, Rast, StructId, TypeRef};

use super::ty::{array_len, lower, Ty, TyNames, Values};

/// A channel between two protection domains.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    /// Its name.
    pub name: String,
    /// Synchrony and direction.
    pub kind: ChannelKind,
    /// The sending end's protection domain.
    pub sender: PdId,
    /// The receiving end's protection domain.
    pub receiver: PdId,
    /// `Σ(c)`: what is sent and received; `byte` when no payload is
    /// declared.
    pub payload: Ty,
    /// The region of the shared buffer, if the channel has one.
    pub buffer: Option<MrId>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A struct, system or program-local, laid out.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Packed size in bytes.
    pub size: u64,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A struct field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// Byte offset in the struct.
    pub offset: u64,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A system const, folded.
#[derive(Debug, Clone, Serialize)]
pub struct Const {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: Ty,
    /// Its value.
    pub value: ConstValue,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// Fold every const, in declaration order; `None` for one that fails.
pub(super) fn consts(rast: &Rast, errors: &mut Vec<Diagnostic>) -> IdVec<ConstId, Option<Const>> {
    let names = TyNames {
        rast,
        program: None,
    };
    let mut values = Values::new();
    let mut out = IdVec::new();
    for c in rast.consts.iter() {
        let var = |id: ConstId| {
            values.get(id).copied().flatten().ok_or_else(|| {
                format!(
                    "'{}' is not a declared constant (constants may only \
                     reference constants declared before them)",
                    rast.consts[id].name
                )
            })
        };
        let size = |t: &TypeRef| sizeof(t, &values, names);
        let node = match (
            lower(&c.ty, &values, names),
            fold_resolved(&c.value, &var, &size),
        ) {
            (Ok(ty), Ok(value)) => fits(&ty, value, names).map(|value| Const {
                name: c.name.clone(),
                ty,
                value,
                span: c.span.clone(),
            }),
            (Err(m), _) | (Ok(_), Err(m)) => Err(m),
        };
        match node {
            Ok(node) => {
                values.push(Some(node.value));
                out.push(Some(node));
            }
            Err(m) => {
                errors.push(Diagnostic::at(
                    format!("constant '{}': {m}", c.name),
                    c.span.clone(),
                    rast.file.clone(),
                ));
                values.push(None);
                out.push(None);
            }
        }
    }
    out
}

/// A folded value against its declared type: the kind, and for an integer
/// the declared width's range.
fn fits(ty: &Ty, value: ConstValue, names: TyNames<'_>) -> Result<ConstValue, String> {
    let range = |p: PrimitiveType, n: i64| match p.value_range() {
        Some((lo, hi)) if (lo..=hi).contains(&n) => Ok(value),
        Some((lo, hi)) => Err(format!("value {n} is out of range for {p} ({lo}..={hi})")),
        None => Err(format!(
            "integer value {n} does not match declared type '{}'",
            ty.display(names)
        )),
    };
    match (ty, value) {
        (Ty::Prim(PrimitiveType::Bool), ConstValue::Bool(_)) => Ok(value),
        (Ty::Prim(p), ConstValue::Int(n)) => range(*p, n),
        (Ty::Addr(None), ConstValue::Int(n)) => range(PrimitiveType::Address, n),
        _ => Err(format!(
            "value {value:?} does not match declared type '{}'",
            ty.display(names)
        )),
    }
}

/// Lay out the system structs with the complete const table.
pub(super) fn structs(
    rast: &Rast,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<StructId, Option<Struct>> {
    let names = TyNames {
        rast,
        program: None,
    };
    layouts(&rast.structs, values, names, &rast.file, errors)
}

/// Lay out each of `decls`; `None` for one that has no fixed size.
pub(super) fn layouts<I: Idx>(
    decls: &IdVec<I, rast::Struct>,
    values: &Values,
    names: TyNames<'_>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<I, Option<Struct>> {
    decls
        .iter()
        .map(|s| match layout(s, values, names) {
            Ok(s) => Some(s),
            Err(m) => {
                errors.push(Diagnostic::at(
                    format!("struct '{}': {m}", s.name),
                    s.span.clone(),
                    file.to_owned(),
                ));
                None
            }
        })
        .collect()
}

/// The packed layout of `s`: each field at the sum of the sizes before it.
fn layout(s: &rast::Struct, values: &Values, names: TyNames<'_>) -> Result<Struct, String> {
    let mut fields = Vec::with_capacity(s.fields.len());
    let mut size = 0u64;
    for f in &s.fields {
        let bytes = field_size(&f.ty, &f.name, values, names)?;
        let ty = lower(&f.ty, values, names).map_err(|m| format!("field '{}': {m}", f.name))?;
        fields.push(Field {
            name: f.name.clone(),
            ty,
            offset: size,
            span: f.span.clone(),
        });
        size = size
            .checked_add(bytes)
            .ok_or_else(|| format!("size of '{}' overflows", s.name))?;
    }
    Ok(Struct {
        name: s.name.clone(),
        fields,
        size,
        span: s.span.clone(),
    })
}

/// The size of a field of type `t`: a primitive must have a fixed width.
fn field_size(
    t: &TypeRef,
    field: &str,
    values: &Values,
    names: TyNames<'_>,
) -> Result<u64, String> {
    match t {
        TypeRef::Prim(p) => p.size_bytes().map(|n| n as u64).ok_or_else(|| {
            format!(
                "field '{field}' has type '{p}' with no fixed size \
                 — use a sized type (e.g. int32, not int)"
            )
        }),
        TypeRef::Struct(r) => layout(names.struct_decl(*r), values, names).map(|s| s.size),
        TypeRef::Array { elem, len } => {
            let len = array_len(len, values, names.rast)
                .map_err(|m| format!("field '{field}': {m}"))?
                .len;
            let elem = field_size(elem, field, values, names)?;
            len.checked_mul(elem)
                .ok_or_else(|| format!("field '{field}': array size overflows"))
        }
    }
}

/// `sizeof(T)` over a written type.
///
/// # Errors
///
/// A primitive with no fixed width, a struct with no fixed size, or an
/// array that does not fold or overflows.
pub(super) fn sizeof(t: &TypeRef, values: &Values, names: TyNames<'_>) -> Result<u64, String> {
    match t {
        TypeRef::Prim(p) => p
            .size_bytes()
            .map(|n| n as u64)
            .ok_or_else(|| format!("sizeof({p}) is not defined (arbitrary-width type)")),
        TypeRef::Struct(r) => layout(names.struct_decl(*r), values, names).map(|s| s.size),
        TypeRef::Array { elem, len } => {
            let len = array_len(len, values, names.rast)?.len;
            let elem = sizeof(elem, values, names)?;
            len.checked_mul(elem)
                .ok_or_else(|| "array size overflow".to_owned())
        }
    }
}

/// Type every channel's payload; `None` for one whose type does not lower.
pub(super) fn channels(
    rast: &Rast,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<ChanId, Option<Channel>> {
    let names = TyNames {
        rast,
        program: None,
    };
    rast.chans
        .iter()
        .map(|ch| {
            let payload = match ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
                Some(t) => lower(t, values, names),
                None => Ok(Ty::Prim(PrimitiveType::Byte)),
            };
            match payload {
                Ok(payload) => Some(Channel {
                    name: ch.name.clone(),
                    kind: ch.kind,
                    sender: ch.sender.pd,
                    receiver: ch.receiver.pd,
                    payload,
                    buffer: ch.buffer.as_ref().map(|b| b.region),
                    span: ch.span.clone(),
                }),
                Err(m) => {
                    errors.push(Diagnostic::at(
                        format!("channel '{}': {m}", ch.name),
                        ch.span.clone(),
                        rast.file.clone(),
                    ));
                    None
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::{LocalStructId, ProgId, StructRef};
    use crate::tast::tree::built;
    use crate::tast::Tast;

    fn system(fis: &str) -> Tast {
        built(fis, &[]).expect("builds").0
    }

    fn rejected(fis: &str) -> String {
        built(fis, &[]).expect_err("rejected").to_string()
    }

    fn size(tast: &Tast, name: &str) -> u64 {
        tast.structs
            .iter()
            .find(|s| s.name == name)
            .expect(name)
            .size
    }

    fn value(tast: &Tast, name: &str) -> ConstValue {
        tast.consts
            .iter()
            .find(|c| c.name == name)
            .expect(name)
            .value
    }

    #[test]
    fn sizes_and_consts_fold() {
        let tast = system(
            "struct Packet { id: uint32; length: uint16; flag: uint8; }
             struct Header { packet: Packet; kind: uint8; }
             const RBD_COUNT: int = 64;
             const RING_BYTES: int = RBD_COUNT * sizeof(Header);",
        );
        assert_eq!(size(&tast, "Packet"), 7);
        assert_eq!(size(&tast, "Header"), 8);
        assert_eq!(value(&tast, "RING_BYTES"), ConstValue::Int(512));
        assert_eq!(
            tast.consts[ConstId::new(1)].ty,
            Ty::Prim(PrimitiveType::Int64)
        );
    }

    #[test]
    fn fields_are_packed_at_their_offsets() {
        let tast =
            system("struct Packet { id: uint32; length: uint16; flag: uint8; data: byte[4]; }");
        let offsets: Vec<(&str, u64)> = tast.structs[StructId::new(0)]
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        assert_eq!(
            offsets,
            vec![("id", 0), ("length", 4), ("flag", 6), ("data", 7)]
        );
        assert_eq!(size(&tast, "Packet"), 11);
    }

    #[test]
    fn an_unsized_field_is_rejected() {
        let e = rejected("struct A { n: int; }");
        assert!(
            e.contains("struct 'A': field 'n' has type 'int' with no fixed size"),
            "{e}"
        );
    }

    #[test]
    fn a_forward_const_reference_is_rejected() {
        let e = rejected("const A: int = B + 1;\nconst B: int = 2;");
        assert!(
            e.contains("constant 'A': 'B' is not a declared constant"),
            "{e}"
        );
    }

    #[test]
    fn a_const_is_checked_against_its_declared_type() {
        let e = rejected("const FLAG: bool = 42;");
        assert!(
            e.contains("constant 'FLAG': integer value 42 does not match declared type 'bool'"),
            "{e}"
        );
        let e = rejected("const N: int = true;");
        assert!(e.contains("does not match declared type 'int64'"), "{e}");
        // -128 fits int8; -129 does not. Literals are unsigned; the declared
        // type bounds the folded value.
        let tast = system("const MIN: int8 = -128;");
        assert_eq!(value(&tast, "MIN"), ConstValue::Int(-128));
        let e = rejected("const TOO_SMALL: int8 = -129;");
        assert!(
            e.contains("constant 'TOO_SMALL': value -129 is out of range for int8 (-128..=127)"),
            "{e}"
        );
        let e = rejected("const BIG: uint8 = 300;");
        assert!(e.contains("out of range for uint8"), "{e}");
        let e = rejected("const NEG: uint = -1;");
        assert!(e.contains("out of range for uint"), "{e}");
        let tast = system("const ON: bool = true; const AT: Address = 0x4000_0000;");
        assert_eq!(value(&tast, "ON"), ConstValue::Bool(true));
        assert_eq!(tast.consts[ConstId::new(1)].ty, Ty::Addr(None));
    }

    #[test]
    fn array_fields_take_literal_and_const_lengths() {
        let tast = system("struct Buf { tag: uint16; data: byte[4]; }");
        assert_eq!(size(&tast, "Buf"), 2 + 4);
        // A length names an earlier const; a later const takes sizeof of
        // the array-bearing struct.
        let tast = system(
            "const PACKET_BUFFER_SIZE: int = 2 * 1024;
             struct Packet { length: uint16; payload: byte[PACKET_BUFFER_SIZE]; }
             const RING_BYTES: int = 4 * sizeof(Packet);",
        );
        assert_eq!(size(&tast, "Packet"), 2 + 2048);
        assert_eq!(value(&tast, "RING_BYTES"), ConstValue::Int(4 * 2050));
        let Ty::Array { len, .. } = &tast.structs[StructId::new(0)].fields[1].ty else {
            panic!("an array");
        };
        assert_eq!(len.written, Some(ConstId::new(0)));
        let tast = system("struct Cell { v: uint32; }\nstruct Grid { cells: Cell[3]; }");
        assert_eq!(size(&tast, "Grid"), 3 * 4);
        let e = rejected("const NOPE: bool = true;\nstruct Buf { data: byte[NOPE]; }");
        assert!(
            e.contains("struct 'Buf': field 'data': array length 'NOPE' is a bool"),
            "{e}"
        );
    }

    #[test]
    fn a_local_struct_is_laid_out_over_local_and_system_structs() {
        let (tast, _) = built(
            "struct Packet { id: uint32; }\nconst RBD_COUNT: int = 4;\nProtectionDomain pd1(1);",
            &[(
                "pd1",
                "struct Rbd { flags: uint16; pkt: Packet; }\nstruct Ring { slots: uint32[RBD_COUNT]; }",
            )],
        )
        .expect("builds");
        let program = &tast.programs[ProgId::new(0)];
        let rbd = &program.structs[LocalStructId::new(0)];
        assert_eq!(rbd.size, 2 + 4);
        assert_eq!(
            rbd.fields[1].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(program.structs[LocalStructId::new(1)].size, 4 * 4);
        assert_eq!(tast.structs.len(), 1);
    }

    #[test]
    fn a_channel_payload_is_typed_or_a_byte() {
        let tast = system(
            "struct Slot { len: uint32; }\nMemoryRegion ring(0x1000);
             ProtectionDomain a(10);\nProtectionDomain b(20);
             Chan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
        );
        assert_eq!(
            tast.chans[ChanId::new(0)].payload,
            Ty::Prim(PrimitiveType::Byte)
        );
        assert_eq!(tast.chans[ChanId::new(0)].buffer, None);
        let typed = &tast.chans[ChanId::new(1)];
        assert_eq!(
            typed.payload,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(typed.buffer, Some(MrId::new(0)));
        assert_eq!((typed.sender, typed.receiver), (PdId::new(0), PdId::new(1)));
    }
}
