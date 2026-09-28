//! Foreign-source readers: the declarations a `.fi` program imports.
//!
//! Everything that turns text into `ast/` lives under `parser/`, including
//! the readers for the files an `import` names. Each reader produces a
//! [`ForeignModule`] of exported functions with *surface* signatures
//! ([`ForeignType`](crate::ast::ForeignType)) — no lowering to fic types
//! happens here; the type system projects the result later
//! (`ty::foreign`), and calling convention and symbol location are the
//! backend's.
//!
//! | file   | reader                                                       |
//! |--------|--------------------------------------------------------------|
//! | `.h`/`.c` | [`c`]: libclang, the real C front end                      |
//! | `.pnk` | [`pancake`]: a scanner over the source — `export fun` headers, annotations, side effects |
//! | `.rs`  | none yet: an incomplete module (`complete == false`)          |

pub mod c;
pub mod pancake;

use std::path::{Path, PathBuf};

use crate::ast::{ForeignLang, ForeignModule};

/// Read the exported functions of an imported file.
///
/// `file` is where the source actually is on disk (what the C reader
/// hands libclang, so a quoted `#include "sibling.h"` resolves against the
/// file's own directory); `path` is the module's identity — its normalised
/// project-relative path, see [`ForeignModules`](crate::ast::ForeignModules).
/// The two coincide in tests, never in the driver.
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
) -> Result<ForeignModule, String> {
    match lang {
        ForeignLang::C => c::read(src, file, path),
        ForeignLang::Pancake => Ok(pancake::read(src, path)),
        ForeignLang::Rust => Ok(ForeignModule {
            path,
            lang,
            fns: Vec::new(),
            complete: false,
        }),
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
        )
        .unwrap();
        assert!(!m.complete);
        assert!(m.fns.is_empty());
        assert_eq!(m.lang, ForeignLang::Rust);
    }

    #[test]
    fn pancake_is_read_without_a_toolchain() {
        let m = parse(
            "export fun 1 f(1 x) { return x; }",
            Path::new("d.pnk"),
            PathBuf::from("d.pnk"),
            ForeignLang::Pancake,
        )
        .unwrap();
        assert!(m.complete);
        assert_eq!(m.fns.len(), 1);
        assert_eq!(m.lang, ForeignLang::Pancake);
    }
}
