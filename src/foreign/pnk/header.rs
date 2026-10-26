//! Pancake's `gen/types.pnk`: the folded constants as `#define`s. Structs
//! are not translated.

use std::fmt::Write as _;

use super::{has_pancake_imports, Pancake};
use crate::ast::RawAst;
use crate::foreign::Header;
use crate::tast::{Const, TyEnv};

impl Header for Pancake {
    fn file(&self) -> &'static str {
        "types.pnk"
    }

    fn needed(&self, rawast: &RawAst) -> bool {
        has_pancake_imports(rawast)
    }

    fn guard(&self) -> &'static str {
        "FIC_GEN_TYPES_PNK"
    }

    fn constants(&self, out: &mut String, _tast: &TyEnv, consts: &[&Const]) {
        for c in consts {
            let _ = writeln!(out, "#define {} {}", c.name, c.value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foreign::export::render;
    use crate::tast::env::built;

    #[test]
    fn types_pnk_defines_the_constants() {
        let (tast, _) =
            built("const ROUNDS: int = 5;\nProtectionDomain p(1);", &[]).expect("types");
        let header = render(&Pancake, &tast.tenv);
        assert!(header.contains("#define ROUNDS 5"), "{header}");
        assert!(!header.contains("ffimicrokit"), "{header}");
    }
}
