//! C's `gen/types.h`, and the C spelling of a `tast` type (`c_ty`,
//! `c_decl`), shared with the C backend.

use std::fmt::Write as _;

use super::C;
use crate::ast::{PrimitiveType, RawAst};
use crate::foreign::Header;
use crate::tast::{Const, Struct, Ty, TyEnv};

impl Header for C {
    fn file(&self) -> &'static str {
        "types.h"
    }

    fn needed(&self, rawast: &RawAst) -> bool {
        !rawast.system.structs.is_empty() || !rawast.system.consts.is_empty()
    }

    fn guard(&self) -> &'static str {
        "FIC_GEN_TYPES_H"
    }

    fn preamble(&self, out: &mut String) {
        out.push_str("#include <stdbool.h>\n#include <stdint.h>\n\n");
    }

    fn structure(&self, out: &mut String, tenv: &TyEnv, s: &Struct) {
        let fields = s.fields.iter().map(|f| c_decl(tenv, &f.ty, &f.name));
        struct_decl(out, &s.name, s.packed, fields, Some(s.size));
    }

    // Under Frama-C a constant is a named object, so a contract keeps its
    // name; Frama-C would expand a macro to its value.
    fn constants(&self, out: &mut String, tenv: &TyEnv, consts: &[&Const]) {
        if consts.is_empty() {
            return;
        }
        out.push_str("#ifdef __FRAMAC__\n");
        for c in consts {
            let decl = c_decl(tenv, &c.ty, &c.name);
            let _ = writeln!(out, "static const {decl} = {};", c.value);
        }
        out.push_str("#else\n");
        for c in consts {
            let _ = writeln!(out, "#define {} {}", c.name, c.value);
        }
        out.push_str("#endif\n");
    }
}

/// `struct <name> { <field declarators>; };`, `__attribute__((packed))`
/// when packed, then, with its size, the layout `_Static_assert`.
fn struct_decl(
    out: &mut String,
    name: &str,
    packed: bool,
    fields: impl IntoIterator<Item = String>,
    size: Option<u64>,
) {
    let attr = if packed {
        "__attribute__((packed)) "
    } else {
        ""
    };
    let _ = writeln!(out, "struct {attr}{name} {{");
    for f in fields {
        let _ = writeln!(out, "    {f};");
    }
    out.push_str("};\n");
    // A C ABI that lays the struct out differently from fic fails the build.
    if let Some(size) = size {
        let _ = writeln!(
            out,
            "_Static_assert(sizeof(struct {name}) == {size}, \"fic: struct {name} layout\");\n"
        );
    }
}

/// The C spelling of a fic scalar.
pub(crate) fn c_prim(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Int | PrimitiveType::Int64 => "int64_t",
        PrimitiveType::Int8 => "int8_t",
        PrimitiveType::Int16 => "int16_t",
        PrimitiveType::Int32 => "int32_t",
        PrimitiveType::UInt | PrimitiveType::UInt64 => "uint64_t",
        PrimitiveType::UInt8 | PrimitiveType::Byte => "uint8_t",
        PrimitiveType::UInt16 => "uint16_t",
        PrimitiveType::UInt32 => "uint32_t",
        PrimitiveType::Bool => "bool",
        PrimitiveType::Address => "uintptr_t",
    }
}

/// A type in C: an address is `uintptr_t`, an array's length its const
/// when written as one.
pub(crate) fn c_ty(tenv: &TyEnv, t: &Ty) -> String {
    match t {
        Ty::Prim(p) => c_prim(*p).to_owned(),
        Ty::Addr(_) => "uintptr_t".to_owned(),
        Ty::Struct(id) => format!("struct {}", tenv.structs[*id].name),
        // For `sizeof` and casts; a declaration uses `c_decl`.
        Ty::Array { elem, .. } => format!("{}[{}]", c_ty(tenv, elem), c_len(tenv, t)),
    }
}

/// A declarator `<type> <name>`, an array's length after the name:
/// `uint8_t buf[N]`.
pub(crate) fn c_decl(tenv: &TyEnv, t: &Ty, name: &str) -> String {
    match t {
        Ty::Array { elem, .. } => {
            format!("{}[{}]", c_decl(tenv, elem, name), c_len(tenv, t))
        }
        _ => format!("{} {name}", c_ty(tenv, t)),
    }
}

/// An array type's length: the const it was written as, else the number.
fn c_len(tenv: &TyEnv, t: &Ty) -> String {
    let Ty::Array { len, .. } = t else {
        unreachable!("only an array has a length");
    };
    match len.written {
        Some(c) => tenv.consts[c].name.clone(),
        None => len.len.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::export::{render, MARKER};
    use crate::tast::env::built;

    #[test]
    fn types_h_declares_structs_and_constants() {
        let (tast, _) = built(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: uint = 64;\n\
             const RING_BYTES: uint = RBD_COUNT * sizeof(Rbd);\n\
             ProtectionDomain a(10);",
            &[],
        )
        .expect("types");
        let h = render(&C, &tast.tenv);
        assert!(h.starts_with(MARKER));
        assert!(h.contains("#ifndef FIC_GEN_TYPES_H"));
        assert!(h.contains("struct Rbd {"));
        assert!(h.contains("    uint16_t flags;"));
        assert!(h.contains("_Static_assert(sizeof(struct Rbd) == 8"));
        assert!(h.contains("#define RBD_COUNT 64"));
        assert!(h.contains("#define RING_BYTES 512"));
        assert!(h.contains(
            "#ifdef __FRAMAC__\n\
             static const uint64_t RBD_COUNT = 64;\n\
             static const uint64_t RING_BYTES = 512;\n\
             #else\n"
        ));
    }

    #[test]
    fn types_h_packs_a_packed_struct() {
        let (tast, _) = built(
            "@attr(packed) struct Wire { a: uint8; b: uint32; }\nProtectionDomain a(10);",
            &[],
        )
        .expect("types");
        let h = render(&C, &tast.tenv);
        assert!(h.contains("struct __attribute__((packed)) Wire {"), "{h}");
        assert!(h.contains("_Static_assert(sizeof(struct Wire) == 5"), "{h}");
    }
}
