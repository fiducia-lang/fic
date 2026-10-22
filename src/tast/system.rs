//! The `.fis` declarations, typed: each channel's payload type, each
//! struct's packed layout, each const's folded value. Memory regions and
//! protection domains carry no type, so `TyEnv` holds `rast`'s own nodes.
//!
//! Consts are typed and folded in declaration order, each in its types
//! (`fold.rs`), a forward reference being an error, with `sizeof` laying
//! a struct out on demand against the consts folded so far. The structs left are laid out after, with the complete const
//! table, each once; fields are packed with no padding, and a struct is
//! acyclic by `rast`'s check.

use std::cell::RefCell;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{ChannelKind, PrimitiveType};
use crate::error::Diagnostic;
use crate::rast::{
    self, ChanId, ChannelEnd, ConstId, Endpoint, Env, IdVec, Idx, PdId, StructId, StructRef,
    TypeRef,
};
use crate::ty::value::ConstValue;

use super::expr::expr;
use super::fold::fold;
use super::scope::{Scope, Site};
use super::ty::{lower, prim, size_of, Ty, TyNames, Values};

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
    /// `Σ(c)`: what is sent and received; a `byte` (`uint8`) when no
    /// payload is declared.
    pub payload: Ty,
    /// The shared buffer: its region and its two mappings.
    pub buffer: Option<rast::Buffer>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

impl Channel {
    /// The end protection domain `pd` holds, if it holds one.
    #[must_use]
    pub fn end(&self, pd: PdId) -> Option<(Endpoint, ChannelEnd)> {
        if self.sender.pd == pd {
            Some((Endpoint::Sender, self.sender))
        } else if self.receiver.pd == pd {
            Some((Endpoint::Receiver, self.receiver))
        } else {
            None
        }
    }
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

/// Type and fold every const, in declaration order; `None` for one that
/// fails. A const's value is typed against its declared type, then folded
/// in its types.
pub(super) fn consts(
    env: &Env,
    layouts: &Layouts<'_>,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<ConstId, Option<Const>> {
    let names = layouts.names;
    let mut values = Values::new();
    let mut out: IdVec<ConstId, Option<Const>> = IdVec::new();
    for c in env.consts.iter() {
        let node = {
            let cx = Scope {
                env,
                values: &values,
                site: Site::System {
                    consts: &out,
                    layouts,
                },
                context: format!("constant '{}': ", c.name),
                base: format!("constant '{}': ", c.name),
            };
            let typed = match lower(&c.ty, &values, names) {
                Ok(ty) => expr(&c.value, Some(&ty), &cx, errors).map(|e| (ty, e)),
                Err(m) => {
                    cx.fail(errors, &m, &c.span);
                    None
                }
            };
            typed.and_then(|(ty, e)| match fold(&e, &cx) {
                Ok(value) => Some(Const {
                    name: c.name.clone(),
                    ty,
                    value,
                    span: c.span.clone(),
                }),
                Err(m) => {
                    cx.fail(errors, &m, &e.span);
                    None
                }
            })
        };
        values.push(node.as_ref().map(|n| n.value));
        out.push(node);
    }
    out
}

/// One arena's structs, laid out on demand: a struct is laid out once,
/// when first sized (by a `sizeof` in a const, by a field of that type,
/// or on its own turn in [`Layouts::finish`]), and kept. A system struct
/// named from a program's arena is read from the system's finished table.
pub(super) struct Layouts<'a> {
    names: TyNames<'a>,
    /// The system structs, laid out, when this is a program's arena.
    system: Option<&'a IdVec<StructId, Option<Struct>>>,
    /// The arena's structs laid out so far, by index.
    done: RefCell<Vec<Option<Struct>>>,
}

impl<'a> Layouts<'a> {
    /// The system's arena.
    pub(super) fn system(env: &'a Env) -> Self {
        Self {
            names: TyNames { env, program: None },
            system: None,
            done: RefCell::new(vec![None; env.structs.len()]),
        }
    }

    /// A program's arena, over the system's finished table.
    pub(super) fn local(
        env: &'a Env,
        program: &'a rast::Program,
        system: &'a IdVec<StructId, Option<Struct>>,
    ) -> Self {
        Self {
            names: TyNames {
                env,
                program: Some(program),
            },
            system: Some(system),
            done: RefCell::new(vec![None; program.structs.len()]),
        }
    }

    /// `sizeof(t)` against the consts folded so far.
    pub(super) fn sizeof(&self, t: &TypeRef, values: &Values) -> Result<u64, String> {
        size_of(t, values, self.names.env, &|r| self.size(r, values))
    }

    /// The size of struct `r`, laid out now if it has not been.
    pub(super) fn size(&self, r: StructRef, values: &Values) -> Result<u64, String> {
        let decl = self.names.struct_decl(r);
        let no_size = || format!("'{}' has no fixed size", decl.name);
        let index = match (r, self.system) {
            (StructRef::System(id), Some(system)) => {
                return system[id].as_ref().map(|s| s.size).ok_or_else(no_size);
            }
            (StructRef::System(id), None) => id.index(),
            (StructRef::Local(id), _) => id.index(),
        };
        if let Some(s) = &self.done.borrow()[index] {
            return Ok(s.size);
        }
        let s = layout(decl, values, self).map_err(|_| no_size())?;
        let size = s.size;
        self.done.borrow_mut()[index] = Some(s);
        Ok(size)
    }

    /// Lay out the rest of the arena with the complete const table; a
    /// struct with no fixed size is reported at its declaration and `None`.
    pub(super) fn finish<I: Idx>(
        self,
        decls: &IdVec<I, rast::Struct>,
        values: &Values,
        file: &str,
        errors: &mut Vec<Diagnostic>,
    ) -> IdVec<I, Option<Struct>> {
        for (index, s) in decls.iter().enumerate() {
            if self.done.borrow()[index].is_some() {
                continue;
            }
            match layout(s, values, &self) {
                Ok(l) => self.done.borrow_mut()[index] = Some(l),
                Err(m) => errors.push(Diagnostic::at(
                    format!("struct '{}': {m}", s.name),
                    s.span.clone(),
                    file,
                )),
            }
        }
        self.done.into_inner().into_iter().collect()
    }
}

/// The packed layout of `s`: each field at the sum of the sizes before it.
fn layout(s: &rast::Struct, values: &Values, layouts: &Layouts<'_>) -> Result<Struct, String> {
    let mut fields = Vec::with_capacity(s.fields.len());
    let mut size = 0u64;
    for f in &s.fields {
        let field = |m: String| format!("field '{}': {m}", f.name);
        let bytes = layouts.sizeof(&f.ty, values).map_err(field)?;
        let ty = lower(&f.ty, values, layouts.names).map_err(field)?;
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

/// Type every channel's payload; `None` for one whose type does not lower.
pub(super) fn channels(
    env: &Env,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<ChanId, Option<Channel>> {
    let names = TyNames { env, program: None };
    env.chans
        .iter()
        .map(|ch| {
            let payload = match ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
                Some(t) => lower(t, values, names),
                None => Ok(prim(PrimitiveType::Byte)),
            };
            match payload {
                Ok(payload) => Some(Channel {
                    name: ch.name.clone(),
                    kind: ch.kind,
                    sender: ch.sender,
                    receiver: ch.receiver,
                    payload,
                    buffer: ch.buffer.clone(),
                    span: ch.span.clone(),
                }),
                Err(m) => {
                    errors.push(Diagnostic::at(
                        format!("channel '{}': {m}", ch.name),
                        ch.span.clone(),
                        env.file.clone(),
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
    use crate::rast::{LocalStructId, MrId, PdId, StructRef};
    use crate::tast::tree::built;
    use crate::tast::TyEnv;

    fn system(fis: &str) -> TyEnv {
        built(fis, &[]).expect("builds").0.tenv
    }

    fn rejected(fis: &str) -> String {
        built(fis, &[]).expect_err("rejected").to_string()
    }

    fn size(tenv: &TyEnv, name: &str) -> u64 {
        tenv.structs
            .iter()
            .find(|s| s.name == name)
            .expect(name)
            .size
    }

    fn value(tenv: &TyEnv, name: &str) -> ConstValue {
        tenv.consts
            .iter()
            .find(|c| c.name == name)
            .expect(name)
            .value
    }

    #[test]
    fn sizes_and_consts_fold() {
        let tenv = system(
            "struct Packet { id: uint32; length: uint16; flag: uint8; }
             struct Header { packet: Packet; kind: uint8; }
             const RBD_COUNT: uint = 64;
             const RING_BYTES: uint = RBD_COUNT * sizeof(Header);",
        );
        assert_eq!(size(&tenv, "Packet"), 7);
        assert_eq!(size(&tenv, "Header"), 8);
        assert_eq!(value(&tenv, "RING_BYTES"), ConstValue::UInt64(512));
        assert_eq!(
            tenv.consts[ConstId::new(1)].ty,
            Ty::Prim(PrimitiveType::UInt64)
        );
    }

    #[test]
    fn fields_are_packed_at_their_offsets() {
        let tenv =
            system("struct Packet { id: uint32; length: uint16; flag: uint8; data: byte[4]; }");
        let offsets: Vec<(&str, u64)> = tenv.structs[StructId::new(0)]
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        assert_eq!(
            offsets,
            vec![("id", 0), ("length", 4), ("flag", 6), ("data", 7)]
        );
        assert_eq!(size(&tenv, "Packet"), 11);
    }

    #[test]
    fn an_unsized_field_is_rejected() {
        let e = rejected("struct A { n: int; }");
        assert!(
            e.contains("struct 'A': field 'n': 'int' has no fixed size"),
            "{e}"
        );
    }

    /// A struct with no fixed size is reported once, at its declaration;
    /// a struct nesting it is reported as nesting an unsized struct.
    #[test]
    fn an_unsized_nested_struct_is_reported_at_each_declaration() {
        let e = rejected("struct Inner { x: int; } struct Outer { h: Inner; }");
        assert!(
            e.contains("struct 'Inner': field 'x': 'int' has no fixed size"),
            "{e}"
        );
        assert!(
            e.contains("struct 'Outer': field 'h': 'Inner' has no fixed size"),
            "{e}"
        );
        assert_eq!(e.matches("no fixed size").count(), 2, "{e}");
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
            e.contains("constant 'FLAG': expected 'bool', found 'int64'"),
            "{e}"
        );
        let e = rejected("const N: int = true;");
        assert!(e.contains("expected 'int64', found 'bool'"), "{e}");
        // -128 fits int8; -129 does not. Literals are unsigned; the declared
        // type bounds the folded value.
        let tenv = system("const MIN: int8 = -128;");
        assert_eq!(value(&tenv, "MIN"), ConstValue::Int8(-128));
        let e = rejected("const TOO_SMALL: int8 = -129;");
        assert!(
            e.contains("constant 'TOO_SMALL': value -129 is out of range for int8 (-128..=127)"),
            "{e}"
        );
        let e = rejected("const BIG: uint8 = 300;");
        assert!(e.contains("out of range for uint8"), "{e}");
        let e = rejected("const NEG: uint = -1;");
        assert!(e.contains("out of range for uint"), "{e}");
        let tenv = system("const ON: bool = true; const AT: Address = 0x4000_0000;");
        assert_eq!(value(&tenv, "ON"), ConstValue::Bool(true));
        assert_eq!(tenv.consts[ConstId::new(1)].ty, Ty::Addr(None));
        // A `uint64` constant takes the type's full range.
        let tenv =
            system("const MASK: uint64 = 0xFFFF_FFFF_FFFF_FFFF; const HALF: uint64 = MASK / 2;");
        assert_eq!(value(&tenv, "MASK"), ConstValue::UInt64(u64::MAX));
        assert_eq!(value(&tenv, "HALF"), ConstValue::UInt64(u64::MAX / 2));
        let e = rejected("const BIG: int64 = 0xFFFF_FFFF_FFFF_FFFF;");
        assert!(
            e.contains("value 18446744073709551615 is out of range for int64"),
            "{e}"
        );
    }

    /// A cast in a constant folds as Rust's `as`.
    #[test]
    fn a_const_cast_folds_as_rusts_as() {
        let tenv = system("const A: uint8 = 300 as uint8; const B: int8 = 200 as uint8 as int8;");
        assert_eq!(value(&tenv, "A"), ConstValue::UInt8(44));
        assert_eq!(value(&tenv, "B"), ConstValue::Int8(-56));
        let e = rejected("const C: bool = 1 as bool;");
        assert!(e.contains("constant 'C': cannot cast to 'bool'"), "{e}");
    }

    /// A const folds in its type: Rust's checked arithmetic in that width.
    #[test]
    fn a_const_is_folded_in_its_type() {
        let tenv = system("const A: uint8 = 200 + 55; const B: int8 = -128 + 127;");
        assert_eq!(value(&tenv, "A"), ConstValue::UInt8(255));
        assert_eq!(value(&tenv, "B"), ConstValue::Int8(-1));
        let e = rejected("const X: uint8 = (200 + 100) - 100;");
        assert!(
            e.contains("constant 'X': '+' overflows uint8: 200 + 100"),
            "{e}"
        );
        let e = rejected("const Z: int = 1 / 0;");
        assert!(e.contains("constant 'Z': division by zero"), "{e}");
        let e = rejected("const S: uint8 = 1 << 9;");
        assert!(
            e.contains("constant 'S': '<<' overflows uint8: 1 << 9"),
            "{e}"
        );
        // Widths are strict in a const as in a body.
        let e = rejected("const N: uint32 = 4; const M: int = N * 2;");
        assert!(
            e.contains("constant 'M': expected 'int64', found 'uint32'"),
            "{e}"
        );
    }

    #[test]
    fn array_fields_take_literal_and_const_lengths() {
        let tenv = system("struct Buf { tag: uint16; data: byte[4]; }");
        assert_eq!(size(&tenv, "Buf"), 2 + 4);
        // A length names an earlier const; a later const takes sizeof of
        // the array-bearing struct.
        let tenv = system(
            "const PACKET_BUFFER_SIZE: uint = 2 * 1024;
             struct Packet { length: uint16; payload: byte[PACKET_BUFFER_SIZE]; }
             const RING_BYTES: uint = 4 * sizeof(Packet);",
        );
        assert_eq!(size(&tenv, "Packet"), 2 + 2048);
        assert_eq!(value(&tenv, "RING_BYTES"), ConstValue::UInt64(4 * 2050));
        let Ty::Array { len, .. } = &tenv.structs[StructId::new(0)].fields[1].ty else {
            panic!("an array");
        };
        assert_eq!(len.written, Some(ConstId::new(0)));
        let tenv = system("struct Cell { v: uint32; }\nstruct Grid { cells: Cell[3]; }");
        assert_eq!(size(&tenv, "Grid"), 3 * 4);
        let e = rejected("const NOPE: bool = true;\nstruct Buf { data: byte[NOPE]; }");
        assert!(
            e.contains("struct 'Buf': field 'data': array length 'NOPE' is a bool"),
            "{e}"
        );
    }

    #[test]
    fn a_local_struct_is_laid_out_over_local_and_system_structs() {
        let (tast, _) = built(
            "struct Packet { id: uint32; }\nconst RBD_COUNT: uint = 4;\nProtectionDomain pd1(1);",
            &[(
                "pd1",
                "struct Rbd { flags: uint16; pkt: Packet; }\nstruct Ring { slots: uint32[RBD_COUNT]; }",
            )],
        )
        .expect("builds");
        let program = &tast.tenv.programs[PdId::new(0)];
        let rbd = &program.structs[LocalStructId::new(0)];
        assert_eq!(rbd.size, 2 + 4);
        assert_eq!(
            rbd.fields[1].ty,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(program.structs[LocalStructId::new(1)].size, 4 * 4);
        assert_eq!(tast.tenv.structs.len(), 1);
    }

    #[test]
    fn a_channel_payload_is_typed_or_a_byte() {
        let tenv = system(
            "struct Slot { len: uint32; }\nMemoryRegion ring(0x1000);
             ProtectionDomain a(10);\nProtectionDomain b(20);
             Chan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
        );
        assert_eq!(
            tenv.chans[ChanId::new(0)].payload,
            Ty::Prim(PrimitiveType::UInt8)
        );
        assert!(tenv.chans[ChanId::new(0)].buffer.is_none());
        let typed = &tenv.chans[ChanId::new(1)];
        assert_eq!(
            typed.payload,
            Ty::Struct(StructRef::System(StructId::new(0)))
        );
        assert_eq!(typed.buffer.as_ref().map(|b| b.region), Some(MrId::new(0)));
        assert_eq!(
            (typed.sender.pd, typed.receiver.pd),
            (PdId::new(0), PdId::new(1))
        );
    }
}
