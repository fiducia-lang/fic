//! C's `gen/types.h`, and the C spelling of a scalar and of a struct
//! declaration, shared with the C backend, which declares the same types
//! in its units.

use std::fmt::Write as _;

use super::C;
use crate::ast::{Fiducia, PrimitiveType};
use crate::foreign::Header;
use crate::rast;
use crate::rast::StructRef;
use crate::tast::{StructView, Tcx, Ty};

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

    fn structure(&self, out: &mut String, tcx: &Tcx, s: StructView<'_>) {
        let fields = s.fields().map(|f| c_decl(tcx, None, f.ty, f.name));
        struct_decl(out, s.name(), fields, Some(s.size()));
    }

    // Under Frama-C a constant is a named object, so a contract keeps its
    // name; Frama-C would expand a macro to its value.
    fn constants(&self, out: &mut String, tcx: &Tcx) {
        if tcx.consts.is_empty() {
            return;
        }
        let consts = || tcx.decls.consts.iter().zip(tcx.consts.iter());
        out.push_str("#ifdef __FRAMAC__\n");
        for (c, folded) in consts() {
            let decl = c_decl(tcx, None, &folded.ty, &c.name);
            let _ = writeln!(out, "static const {decl} = {};", folded.value);
        }
        out.push_str("#else\n");
        for (c, folded) in consts() {
            let _ = writeln!(out, "#define {} {}", c.name, folded.value);
        }
        out.push_str("#endif\n");
    }
}

/// `struct <name> { <field declarators>; };`, then, with its size, the
/// layout `_Static_assert`.
pub(crate) fn struct_decl(
    out: &mut String,
    name: &str,
    fields: impl IntoIterator<Item = String>,
    size: Option<u64>,
) {
    let _ = writeln!(out, "struct {name} {{");
    for f in fields {
        let _ = writeln!(out, "    {f};");
    }
    out.push_str("};\n");
    // A C ABI that pads differently from fic's packed size fails the build.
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
/// when written as one; `program`'s local structs by their names.
///
/// # Panics
///
/// A local struct and no `program`.
pub(crate) fn c_ty(tcx: &Tcx, program: Option<&rast::Program>, t: &Ty) -> String {
    match t {
        Ty::Prim(p) => c_prim(*p).to_owned(),
        Ty::Addr(_) => "uintptr_t".to_owned(),
        Ty::Struct(StructRef::System(id)) => format!("struct {}", tcx.decls.structs[*id].name),
        Ty::Struct(StructRef::Local(id)) => {
            let program = program.expect("a local struct is a program's");
            format!("struct {}", program.structs[*id].name)
        }
        // For `sizeof` and casts; a declaration uses `c_decl`.
        Ty::Array { elem, .. } => format!("{}[{}]", c_ty(tcx, program, elem), c_len(tcx, t)),
    }
}

/// A declarator `<type> <name>`, an array's length after the name:
/// `uint8_t buf[N]`.
pub(crate) fn c_decl(tcx: &Tcx, program: Option<&rast::Program>, t: &Ty, name: &str) -> String {
    match t {
        Ty::Array { elem, .. } => {
            format!("{}[{}]", c_decl(tcx, program, elem, name), c_len(tcx, t))
        }
        _ => format!("{} {name}", c_ty(tcx, program, t)),
    }
}

/// An array type's length: the const it was written as, else the number.
fn c_len(tcx: &Tcx, t: &Ty) -> String {
    let Ty::Array { len, .. } = t else {
        unreachable!("only an array has a length");
    };
    match len.written {
        Some(c) => tcx.decls.consts[c].name.clone(),
        None => len.len.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::export::{render, MARKER};
    use crate::tast::tree::built;

    #[test]
    fn types_h_declares_structs_and_constants() {
        let (tcx, _, _) = built(
            "struct Rbd { flags: uint16; length: uint16; addr: uint32; }\n\
             const RBD_COUNT: uint = 64;\n\
             const RING_BYTES: uint = RBD_COUNT * sizeof(Rbd);\n\
             ProtectionDomain a(10);",
            &[],
        )
        .expect("types");
        let h = render(&C, &tcx);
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
