//! A value's bytes, copied out of the PD without its padding ([`fields`]).
//!
//! Why: a value sent to another PD is copied as bytes, and C leaves a
//! struct's padding bytes unspecified (C11 6.2.6.1p6), even after a
//! `memset`: whatever was on the sender's stack would reach the receiver.
//! So the bytes go into a zeroed buffer one field at a time, each at its
//! offset, and the padding stays zero. A value with no padding is one copy.

use std::fmt::Write as _;

use crate::ccfg::ring::bytes;
use crate::tast::{Ty, TyEnv};

/// Copy lvalue `src`, of type `ty`, into the zeroed `char *` buffer `dst`,
/// field by field, skipping padding.
pub(super) fn fields(tenv: &TyEnv, ty: &Ty, src: &str, dst: &str) -> String {
    let mut out = String::new();
    leaves(tenv, ty, src, &Offset::at(dst), 0, &mut out);
    out
}

/// A byte offset into the buffer: a constant, plus each enclosing loop's
/// index times its stride.
#[derive(Clone)]
struct Offset {
    /// The buffer, and the loop terms: `dst + i0 * 16 + …`.
    base: String,
    /// The constant part.
    bytes: u64,
}

impl Offset {
    fn at(dst: &str) -> Self {
        Self {
            base: dst.to_string(),
            bytes: 0,
        }
    }

    fn plus(&self, bytes: u64) -> Self {
        Self {
            base: self.base.clone(),
            bytes: self.bytes + bytes,
        }
    }
}

/// `src`'s copy: one `memcpy` for a value with no padding, else each
/// field's, and a loop over an array whose elements have padding.
fn leaves(tenv: &TyEnv, ty: &Ty, src: &str, at: &Offset, depth: usize, out: &mut String) {
    let pad = " ".repeat(4 * depth);
    if !padded(tenv, ty) {
        let _ = writeln!(
            out,
            "{pad}__builtin_memcpy({} + {}, &({src}), {});",
            at.base,
            at.bytes,
            bytes(tenv, ty)
        );
        return;
    }
    match ty {
        Ty::Struct(id) => {
            for field in &tenv.structs[*id].fields {
                let src = format!("{src}.{}", field.name);
                leaves(tenv, &field.ty, &src, &at.plus(field.offset), depth, out);
            }
        }
        Ty::Array { elem, len } => {
            let i = format!("fic_i{depth}");
            let stride = bytes(tenv, elem);
            let _ = writeln!(
                out,
                "{pad}for (size_t {i} = 0; {i} < {}; {i}++) {{",
                len.len
            );
            let inner = Offset {
                base: format!("{} + {i} * {stride}", at.base),
                bytes: at.bytes,
            };
            leaves(tenv, elem, &format!("{src}[{i}]"), &inner, depth + 1, out);
            let _ = writeln!(out, "{pad}}}");
        }
        Ty::Prim(_) | Ty::Addr(_) => unreachable!("a scalar has no padding"),
    }
}

/// Whether `ty`'s bytes include padding: a struct's beyond its fields', or
/// any element's or field's.
pub(super) fn padded(tenv: &TyEnv, ty: &Ty) -> bool {
    match ty {
        Ty::Prim(_) | Ty::Addr(_) => false,
        Ty::Array { elem, .. } => padded(tenv, elem),
        Ty::Struct(id) => {
            let s = &tenv.structs[*id];
            let filled: u64 = s.fields.iter().map(|f| bytes(tenv, &f.ty)).sum();
            filled != s.size || s.fields.iter().any(|f| padded(tenv, &f.ty))
        }
    }
}
