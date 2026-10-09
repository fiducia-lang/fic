//! Foreign declarations: the functions a program can call through an
//! `import "file" as alias;`, and the readers that produce them from
//! the imported source. No toolchain is embedded beyond what a reader
//! itself needs (libclang for C; the Pancake reader and this module's own
//! types need nothing).
//!
//! fic reads the imported source itself and records each exported function
//! as an AST node (rustc's `ast::ForeignMod`/`ForeignItemKind::Fn`, but
//! derived rather than hand-written). One [`ForeignModule`] per imported
//! file lives in [`ForeignModules`], beside the rest of the AST; the symbol
//! table indexes its functions like any other declaration, and the type
//! system projects a [`ForeignFn`] to a function type (`ty::foreign`, one
//! lowering per language).
//!
//! Signatures are kept in a **surface** form ([`ForeignType`]): the type as
//! the foreign language spells it, reduced to what any C-ABI boundary can
//! express. Lowering to fic types (`uint8_t` → a fic scalar, a pointer →
//! `Address`, `struct Slot` → a fic struct) is the type system's job, not
//! this module's.
//!
//! Which files can be imported, what counts as exported, and how each is
//! read:
//!
//! | file      | language | reader                                                | exported functions |
//! |-----------|----------|--------------------------------------------------------|--------------------|
//! | `.h`/`.c` | C        | [`c`]: libclang, the real C front end                   | non-`static`, non-`inline` prototypes/definitions |
//! | `.pnk`    | Pancake  | [`pnk`]: a scanner, no toolchain; its `/@ … @/` contracts parsed by the `pancake2viper` crate and lowered in `pnk::contract` | `export fun` (≤ 4 word arguments, one word return), with its `/@ … @/` annotations |
//! | `.rs`     | Rust     | [`rust`]: none yet (`complete == false`)                | — |
//!
//! Calling convention, layout, symbol location and any runtime set-up
//! (Pancake's heap initialisation) are the backend's concern, not this
//! module's. This module keeps what the reader found — a [`ForeignContract`]
//! beside each signature; `pnk::contract` and `c::acsl` give it meaning.

pub mod c;
pub mod contract;
mod module;
pub mod pnk;
pub mod rust;

use std::path::{Path, PathBuf};

pub use module::{
    Annotation, ContractSource, ForeignContract, ForeignFn, ForeignLang, ForeignModule,
    ForeignModules, ForeignParam, ForeignType,
};

/// Read the exported functions of an imported file.
///
/// `file` is where the source actually is on disk (what the C reader
/// hands libclang, so a quoted `#include "sibling.h"` resolves against the
/// file's own directory); `path` is the module's identity — its normalised
/// project-relative path, see [`ForeignModules`].
/// The two coincide in tests, never in the driver. `includes` join a C
/// file's include path.
///
/// # Errors
///
/// If `lang` is [`ForeignLang::C`] and libclang cannot be loaded (not
/// installed, or not found on `LIBCLANG_PATH`), a message suitable for a
/// [`Diagnostic`](crate::error::Diagnostic) at the `import` site.
pub fn parse(
    src: &str,
    file: &Path,
    path: PathBuf,
    lang: ForeignLang,
    includes: &[PathBuf],
) -> Result<ForeignModule, String> {
    match lang {
        ForeignLang::C => c::read(src, file, path, includes),
        ForeignLang::Pancake => Ok(pnk::read(src, path)),
        ForeignLang::Rust => Ok(rust::read(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_is_an_incomplete_module() {
        let m = parse(
            "fn x() {}",
            Path::new("d.rs"),
            PathBuf::from("d.rs"),
            ForeignLang::Rust,
            &[],
        )
        .unwrap();
        assert!(!m.complete);
        assert!(m.ffi.is_empty());
        assert_eq!(m.lang, ForeignLang::Rust);
    }

    #[test]
    fn pancake_is_read_without_a_toolchain() {
        let m = parse(
            "export fun 1 f(1 x) { return x; }",
            Path::new("d.pnk"),
            PathBuf::from("d.pnk"),
            ForeignLang::Pancake,
            &[],
        )
        .unwrap();
        assert!(m.complete);
        assert_eq!(m.ffi.len(), 1);
        assert_eq!(m.lang, ForeignLang::Pancake);
    }
}
