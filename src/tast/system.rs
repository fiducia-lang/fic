//! Typing the `.fis` declarations: each channel's payload type, each
//! struct's layout, each const's folded value. Memory regions and
//! protection domains carry no type, so `TyEnv` holds `rast`'s own nodes.
//!
//! Consts are typed and folded in declaration order, each in its types
//! (`fold.rs`), a forward reference being an error, with `sizeof` laying
//! a struct out on demand against the consts folded so far. The structs
//! left are laid out after, with the complete const table, each once. The
//! layout is C's on the target: each field at its natural alignment, the
//! size rounded up to the struct's. A struct is acyclic by `rast`'s check.

use std::cell::RefCell;

use crate::base::{ChanId, ConstId, IdVec, StructId, TypeRef};
use crate::error::Diagnostic;
use crate::rast::{self, Env};

use super::expr::expr;
use super::fold::fold;
use super::scope::{Scope, Site};
use super::ty::{align_of, array_len, lower, size_of, Values};
use super::{Channel, Const, Field, Struct};

/// Type and fold every const, in declaration order; `None` for one that
/// fails. A const's value is typed against its declared type, then folded
/// in its types.
pub(super) fn type_consts(
    env: &Env,
    layouts: &Layouts<'_>,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<ConstId, Option<Const>> {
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
            let typed = match lower(&c.ty, &values, env) {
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

/// The system's structs, laid out on demand: a struct is laid out once,
/// when first sized (by a `sizeof` in a const, by a field of that type,
/// or on its own turn in [`Layouts::lay_out`]), and kept.
pub(super) struct Layouts<'a> {
    env: &'a Env,
    /// The structs laid out so far.
    done: RefCell<IdVec<StructId, Option<Struct>>>,
}

impl<'a> Layouts<'a> {
    pub(super) fn new(env: &'a Env) -> Self {
        Self {
            env,
            done: RefCell::new(env.structs.iter().map(|_| None).collect()),
        }
    }

    /// `sizeof(t)` against the consts folded so far.
    pub(super) fn sizeof(&self, t: &TypeRef, values: &Values) -> Result<u64, String> {
        size_of(t, values, self.env, &|id| self.size(id, values))
    }

    /// The alignment of `t` against the consts folded so far.
    fn alignof(&self, t: &TypeRef, values: &Values) -> Result<u64, String> {
        align_of(t, &|id| self.laid_out(id, values).map(|(_, align)| align))
    }

    /// The size of struct `id`, laid out now if it has not been.
    pub(super) fn size(&self, id: StructId, values: &Values) -> Result<u64, String> {
        self.laid_out(id, values).map(|(size, _)| size)
    }

    /// Struct `id`'s size and alignment, laid out now if it has not been.
    fn laid_out(&self, id: StructId, values: &Values) -> Result<(u64, u64), String> {
        if let Some(s) = &self.done.borrow()[id] {
            return Ok((s.size, s.align));
        }
        let decl = &self.env.structs[id];
        let s =
            layout(decl, values, self).map_err(|_| format!("'{}' has no fixed size", decl.name))?;
        let laid = (s.size, s.align);
        self.done.borrow_mut()[id] = Some(s);
        Ok(laid)
    }

    /// Lay out the rest with the complete const table; a struct with no
    /// fixed size is reported at its declaration and `None`.
    pub(super) fn lay_out(
        self,
        values: &Values,
        errors: &mut Vec<Diagnostic>,
    ) -> IdVec<StructId, Option<Struct>> {
        for (id, s) in self.env.structs.iter_enumerated() {
            if self.done.borrow()[id].is_some() {
                continue;
            }
            match layout(s, values, &self) {
                Ok(l) => self.done.borrow_mut()[id] = Some(l),
                Err(m) => errors.push(Diagnostic::at(
                    format!("struct '{}': {m}", s.name),
                    s.span.clone(),
                    self.env.file.clone(),
                )),
            }
        }
        self.done.into_inner()
    }
}

/// C's layout of `s`: each field at the first offset after the one before
/// that is a multiple of its alignment; the size rounded up to the largest.
/// A packed struct's alignment, and so each of its fields', is 1.
fn layout(s: &rast::Struct, values: &Values, layouts: &Layouts<'_>) -> Result<Struct, String> {
    let overflow = || format!("size of '{}' overflows", s.name);
    let mut fields = Vec::with_capacity(s.fields.len());
    let mut size = 0u64;
    let mut align = 1u64;
    for f in &s.fields {
        let field = |m: String| format!("field '{}': {m}", f.name);
        let bytes = layouts.sizeof(&f.ty, values).map_err(field)?;
        let field_align = if s.packed {
            1
        } else {
            layouts.alignof(&f.ty, values).map_err(field)?
        };
        let ty = lower(&f.ty, values, layouts.env).map_err(field)?;
        let offset = size
            .checked_next_multiple_of(field_align)
            .ok_or_else(overflow)?;
        fields.push(Field {
            name: f.name.clone(),
            ty,
            offset,
            span: f.span.clone(),
        });
        size = offset.checked_add(bytes).ok_or_else(overflow)?;
        align = align.max(field_align);
    }
    Ok(Struct {
        name: s.name.clone(),
        packed: s.packed,
        fields,
        size: size.checked_next_multiple_of(align).ok_or_else(overflow)?,
        align,
        span: s.span.clone(),
    })
}

/// Type every channel's payload, `Σ(c)`, its buffer's type or a `Sync
/// Chan<T>`'s `T`: an unbuffered
/// channel carries none. `None` for one whose type does not lower.
pub(super) fn type_channels(
    env: &Env,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> IdVec<ChanId, Option<Channel>> {
    env.chans
        .iter()
        .map(|ch| {
            let payload = match (&ch.buffer, &ch.payload) {
                (Some(b), _) => lower(&b.payload, values, env).map(Some),
                (None, Some(t)) => lower(t, values, env).map(Some),
                (None, None) => Ok(None),
            };
            let capacity = ch
                .buffer
                .as_ref()
                .and_then(|b| b.capacity.as_ref())
                .map(|n| array_len(n, values, env).map(|n| n.len))
                .transpose()
                .map_err(|m| format!("capacity: {m}"));
            match payload.and_then(|p| capacity.map(|c| (p, c))) {
                Ok((payload, capacity)) => Some(Channel {
                    name: ch.name.clone(),
                    kind: ch.kind,
                    sender: ch.sender,
                    receiver: ch.receiver,
                    payload,
                    buffer: ch.buffer.clone(),
                    capacity,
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
    use crate::ast::PrimitiveType;
    use crate::base::{Idx, MrId, PdId};
    use crate::tast::env::built;
    use crate::tast::{Ty, TyEnv};
    use crate::ty::value::ConstValue;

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
        // Packet: 7 bytes of fields, padded to uint32's 4; Header: Packet,
        // then a byte, padded to 12.
        assert_eq!(size(&tenv, "Packet"), 8);
        assert_eq!(size(&tenv, "Header"), 12);
        assert_eq!(value(&tenv, "RING_BYTES"), ConstValue::UInt64(768));
        assert_eq!(
            tenv.consts[ConstId::new(1)].ty,
            Ty::Prim(PrimitiveType::UInt64)
        );
    }

    fn offsets(tenv: &TyEnv, id: usize) -> Vec<(&str, u64)> {
        tenv.structs[StructId::new(id)]
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect()
    }

    #[test]
    fn fields_are_at_c_offsets_and_the_size_is_padded() {
        let tenv =
            system("struct Packet { id: uint32; length: uint16; flag: uint8; data: byte[4]; }");
        assert_eq!(
            offsets(&tenv, 0),
            vec![("id", 0), ("length", 4), ("flag", 6), ("data", 7)]
        );
        assert_eq!(size(&tenv, "Packet"), 12, "rounded up to uint32's 4");
    }

    #[test]
    fn a_field_waits_for_its_alignment() {
        let tenv = system(
            "struct Inner { tag: uint8; word: uint32; }
             struct Outer { a: uint8; b: uint64; c: uint16; codes: uint16[3]; inner: Inner; }",
        );
        assert_eq!(offsets(&tenv, 0), vec![("tag", 0), ("word", 4)]);
        assert_eq!(size(&tenv, "Inner"), 8);
        assert_eq!(
            offsets(&tenv, 1),
            vec![("a", 0), ("b", 8), ("c", 16), ("codes", 18), ("inner", 24)]
        );
        assert_eq!(size(&tenv, "Outer"), 32);
        assert_eq!(tenv.structs[StructId::new(1)].align, 8);
    }

    #[test]
    fn a_packed_struct_has_no_padding() {
        let tenv = system(
            "struct Inner { tag: uint8; word: uint32; }
             @attr(packed) struct Wire { a: uint8; b: uint32; inner: Inner; }
             struct Outer { c: uint8; wire: Wire; }",
        );
        assert_eq!(offsets(&tenv, 1), vec![("a", 0), ("b", 1), ("inner", 5)]);
        assert_eq!(size(&tenv, "Wire"), 13, "Inner keeps its own padding");
        assert_eq!(tenv.structs[StructId::new(1)].align, 1);
        assert_eq!(offsets(&tenv, 2), vec![("c", 0), ("wire", 1)]);
        assert_eq!(size(&tenv, "Outer"), 14);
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
    fn a_buffered_channel_carries_its_payload() {
        let tenv = system(
            "struct Slot { len: uint32; }\nMemoryRegion ring(0x1000);
             ProtectionDomain a(10);\nProtectionDomain b(20);
             Chan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
        );
        assert_eq!(tenv.chans[ChanId::new(0)].payload, None);
        assert!(tenv.chans[ChanId::new(0)].buffer.is_none());
        let typed = &tenv.chans[ChanId::new(1)];
        assert_eq!(typed.payload, Some(Ty::Struct(StructId::new(0))));
        assert_eq!(typed.buffer.as_ref().map(|b| b.region), Some(MrId::new(0)));
        assert_eq!(
            (typed.sender.pd, typed.receiver.pd),
            (PdId::new(0), PdId::new(1))
        );
    }
}
