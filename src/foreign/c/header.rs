//! C's `gen/types.h`, and how C spells a fic type — shared with the C
//! backend, which declares the same types in its units.

use std::fmt::Write as _;

use super::C;
use crate::ast::{ConstDecl, Fiducia, PrimitiveType, StructDecl, Type};
use crate::foreign::Header;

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

    // Frama-C expands macros inside ACSL too, so a contract naming a
    // constant would reach fic as its value. Under Frama-C each constant is
    // a named C object instead, which the contract keeps by name.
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

/// `#include` guard for a generated types header. Filename stems may contain
/// characters that are invalid in a macro name (e.g. `-`); map them to `_`.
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
pub(crate) fn render_struct(out: &mut String, s: &StructDecl, size: Option<&u64>) {
    let _ = writeln!(out, "struct {} {{", s.name);
    for f in &s.fields {
        let _ = writeln!(out, "    {};", c_decl(&f.ty, &f.name));
    }
    out.push_str("};\n");
    // The compiler computed the packed size; if the C ABI pads differently
    // the layouts diverge silently, so fail the C build instead.
    if let Some(size) = size {
        let _ = writeln!(
            out,
            "_Static_assert(sizeof(struct {}) == {size}, \"fic: struct {} layout\");\n",
            s.name, s.name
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

/// A surface type in C (headers and `sizeof`, where a named array length
/// keeps its `#define`d name).
pub(crate) fn c_type(t: &Type) -> String {
    match t {
        Type::Primitive(p) => c_prim(*p).to_string(),
        Type::Struct(name) => format!("struct {name}"),
        // Valid inside `sizeof(...)`; declarations use `c_decl` so the
        // dimension lands on the declarator.
        Type::Array { elem, size } => format!("{}[{size}]", c_type(elem)),
    }
}

/// A C declarator `<type> <name>` for a surface type, any fixed-size array
/// dimension after the name: `byte buf[N]` → `uint8_t buf[N]`.
pub(crate) fn c_decl(ty: &Type, name: &str) -> String {
    match ty {
        Type::Array { elem, size } => format!("{}[{size}]", c_decl(elem, name)),
        _ => format!("{} {name}", c_type(ty)),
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
             const RBD_COUNT: int = 64;\n\
             const RING_BYTES: int = RBD_COUNT * sizeof(Rbd);\n\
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
        // Under Frama-C each constant is a named object, not a macro.
        assert!(h.contains(
            "#ifdef __FRAMAC__\n\
             static const int64_t RBD_COUNT = 64;\n\
             static const int64_t RING_BYTES = 512;\n\
             #else\n"
        ));
    }
}
