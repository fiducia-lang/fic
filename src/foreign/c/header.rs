//! C's `gen/types.h`, and how C spells a fic type — shared with the C
//! backend, which declares the same types in its units.

use std::fmt::Write as _;

use super::C;
use crate::ast::{ConstDecl, Fiducia, PrimitiveType, StructDecl, Type};
use crate::foreign::Header;
use crate::ty::Ty;

impl Header for C {
    fn file(&self) -> &'static str {
        "types.h"
    }

    fn needed(&self, fiducia: &Fiducia) -> bool {
        !fiducia.system.structs.is_empty() || !fiducia.system.consts.is_empty()
    }

    fn guard(&self) -> &'static str {
        "FIC_GEN_TYPES_H"
    }

    fn preamble(&self, out: &mut String) {
        out.push_str("#include <stdbool.h>\n#include <stdint.h>\n\n");
    }

    fn structure(&self, out: &mut String, s: &StructDecl, size: Option<&u64>) {
        render_struct(out, s, size);
    }

    // Under Frama-C a constant is a named object, so a contract keeps its
    // name; Frama-C would expand a macro to its value.
    fn constants(&self, out: &mut String, consts: &[(&ConstDecl, String)]) {
        if consts.is_empty() {
            return;
        }
        out.push_str("#ifdef __FRAMAC__\n");
        for (c, v) in consts {
            let _ = writeln!(out, "static const {} = {v};", c_decl(&c.ty, &c.name));
        }
        out.push_str("#else\n");
        for (c, v) in consts {
            let _ = writeln!(out, "#define {} {v}", c.name);
        }
        out.push_str("#endif\n");
    }
}

/// The include guard for `stem`; characters invalid in a macro become `_`.
pub(crate) fn header_guard(stem: &str) -> String {
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("FIC_{stem}_TYPES_H")
}

/// One struct declaration plus its layout `_Static_assert`.
fn render_struct(out: &mut String, s: &StructDecl, size: Option<&u64>) {
    let _ = writeln!(out, "struct {} {{", s.name);
    for f in &s.fields {
        let _ = writeln!(out, "    {};", c_decl(&f.ty, &f.name));
    }
    out.push_str("};\n");
    // A C ABI that pads differently from fic's packed size fails the build.
    if let Some(size) = size {
        let _ = writeln!(
            out,
            "_Static_assert(sizeof(struct {}) == {size}, \"fic: struct {} layout\");\n",
            s.name, s.name
        );
    }
}

/// The C spelling of a fic scalar.
fn c_prim(p: PrimitiveType) -> &'static str {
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

/// A surface type in C; a named array length keeps its `#define`d name.
pub(crate) fn c_type(t: &Type) -> String {
    match t {
        Type::Primitive(p) => c_prim(*p).to_string(),
        Type::Struct(name) => format!("struct {name}"),
        // For `sizeof`; a declaration uses `c_decl`.
        Type::Array { elem, size } => format!("{}[{size}]", c_type(elem)),
    }
}

/// `<type> <name>`, an array's dimension after the name: `uint8_t buf[N]`.
pub(crate) fn c_decl(ty: &Type, name: &str) -> String {
    match ty {
        Type::Array { elem, size } => format!("{}[{size}]", c_decl(elem, name)),
        _ => format!("{} {name}", c_type(ty)),
    }
}

/// The C spelling of a semantic type.
pub(crate) fn c_ty(t: &Ty) -> String {
    match t {
        Ty::Prim(p) => c_prim(*p).to_string(),
        Ty::AddrIn(_) => "uintptr_t".to_string(),
        Ty::Struct(name) => format!("struct {name}"),
        Ty::Array { elem, len } => format!("{}[{len}]", c_ty(elem)),
    }
}

/// A C declarator `<type> <name>` for a semantic type, the array length on
/// the declarator.
pub(crate) fn c_decl_ty(t: &Ty, name: &str) -> String {
    match t {
        Ty::Array { elem, len } => format!("{}[{len}]", c_decl_ty(elem, name)),
        _ => format!("{} {name}", c_ty(t)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::export::{render, MARKER};
    use crate::parser::parse_system;
    use crate::pass::const_eval::data_layer;

    #[test]
    fn types_h_declares_structs_and_constants() {
        let system = parse_system(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: uint = 64;\n\
             const RING_BYTES: uint = RBD_COUNT * sizeof(Rbd);\n\
             ProtectionDomain a(10);",
        )
        .unwrap();
        let h = render(&C, &system, &data_layer(&system));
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
}
