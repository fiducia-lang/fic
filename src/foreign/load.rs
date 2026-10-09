//! Reading an imported file with its language's [`Reader`].
//!
//! A reader turns a file into its exported functions with their surface
//! signatures and each function's contract as written: the FFI spec. Each
//! language's reader lives in its directory (`c/clang.rs`, `pnk/pnk.rs`);
//! Rust has none yet, so its imports load as an incomplete module whose
//! calls go unchecked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{c, pnk, ForeignLang, ForeignModule};

/// One foreign language's reader.
pub trait Reader {
    /// The exported functions of the file `src`, read from `file` on disk,
    /// stored under its identity `path`. `includes` join a C file's include
    /// path.
    ///
    /// # Errors
    ///
    /// A message for a diagnostic at the `import` naming the file.
    fn read(
        &self,
        src: &str,
        file: &Path,
        path: PathBuf,
        includes: &[PathBuf],
    ) -> Result<ForeignModule, String>;
}

/// No reader yet: the alias resolves, the functions are unknown.
struct Rust;

impl Reader for Rust {
    fn read(
        &self,
        _: &str,
        _: &Path,
        path: PathBuf,
        _: &[PathBuf],
    ) -> Result<ForeignModule, String> {
        Ok(ForeignModule {
            path,
            lang: ForeignLang::Rust,
            ffi: Vec::new(),
            contracts: BTreeMap::new(),
            complete: false,
        })
    }
}

/// The reader for `lang`.
fn reader(lang: ForeignLang) -> &'static dyn Reader {
    match lang {
        ForeignLang::C => &c::C,
        ForeignLang::Pancake => &pnk::Pancake,
        ForeignLang::Rust => &Rust,
    }
}

/// Read one imported file with its language's reader.
///
/// `file` is where the source is on disk, so a C file's quoted
/// `#include "sibling.h"` resolves against its own directory; `path` is the
/// module's identity (see [`ForeignModules`](super::ForeignModules)). The two coincide in tests,
/// never in [`load`].
///
/// # Errors
///
/// The reader's: for C, libclang could not be loaded.
pub fn parse(
    src: &str,
    file: &Path,
    path: PathBuf,
    lang: ForeignLang,
    includes: &[PathBuf],
) -> Result<ForeignModule, String> {
    reader(lang).read(src, file, path, includes)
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
