//! Pancake's `gen/types.pnk`: a `#define` per folded constant, under the
//! name the `.fis` declares and a contract prints, then a verifier
//! declaration for each of [`MICROKIT_FFI`], so a program calling one
//! declares nothing itself. Structs are not translated.

use std::fmt::Write as _;

use super::{has_pancake_imports, Pancake, MICROKIT_FFI};
use crate::ast::{ConstDecl, Fiducia};
use crate::foreign::Header;

impl Header for Pancake {
    fn file(&self) -> &'static str {
        "types.pnk"
    }

    fn needed(&self, fiducia: &Fiducia) -> bool {
        has_pancake_imports(fiducia)
    }

    fn guard(&self) -> &'static str {
        "FIC_GEN_TYPES_PNK"
    }

    fn constants(&self, out: &mut String, consts: &[(&ConstDecl, String)]) {
        for (c, v) in consts {
            let _ = writeln!(out, "#define {} {v}", c.name);
        }
    }

    fn trailer(&self, out: &mut String) {
        out.push_str("\n/* The Microkit FFIs fic provides. */\n");
        for name in MICROKIT_FFI {
            let _ = writeln!(
                out,
                "/@ method ffi{name}(c: Int, cl: Int, a: Int, al: Int) @/"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::export::render;
    use crate::parser::parse_system;
    use crate::pass::const_eval::data_layer;

    #[test]
    fn types_pnk_declares_the_microkit_ffis() {
        let system =
            parse_system("const ROUNDS: int = 5;\nProtectionDomain p(1);").expect("system parses");
        let header = render(&Pancake, &system, &data_layer(&system));
        assert!(header.contains("#define ROUNDS 5"), "{header}");
        for name in ["putc", "put8", "put32", "puts"] {
            assert!(
                header.contains(&format!(
                    "/@ method ffimicrokit_dbg_{name}(c: Int, cl: Int, a: Int, al: Int) @/"
                )),
                "{header}"
            );
        }
        // Inside the guard, so a second include declares nothing twice.
        let endif = header.find("#endif").unwrap();
        assert!(header.find("ffimicrokit_dbg_puts").unwrap() < endif);
    }
}
