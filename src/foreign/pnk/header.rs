//! Pancake's `gen/types.pnk`: the folded constants as `#define`s and the
//! verifier declarations of [`MICROKIT_FFI`]. Structs are not translated.

use std::fmt::Write as _;

use super::{has_pancake_imports, Pancake, MICROKIT_FFI};
use crate::ast::Fiducia;
use crate::foreign::Header;
use crate::tast::Tcx;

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

    fn constants(&self, out: &mut String, tcx: &Tcx) {
        for (c, folded) in tcx.decls.consts.iter().zip(tcx.consts.iter()) {
            let _ = writeln!(out, "#define {} {}", c.name, folded.value);
        }
    }

    // Deprecated: goes with filib's Pancake debug FFIs, once debug output is
    // written in the `.fi` program.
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
    use crate::tast::tree::built;

    #[test]
    fn types_pnk_declares_the_microkit_ffis() {
        let (tcx, _, _) =
            built("const ROUNDS: int = 5;\nProtectionDomain p(1);", &[]).expect("types");
        let header = render(&Pancake, &tcx);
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
