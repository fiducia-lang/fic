//! Loading imports: every file the programs import is read once, by its
//! language's [`Reader`], into the [`ForeignModules`] store, and each
//! `Import` records the normalised path it resolved to — the one write the
//! front end makes to the AST.
//!
//! A reader turns a file into its exported functions with their surface
//! signatures and each function's contract as written: the FFI spec. Each
//! language's reader lives in its directory (`c/clang.rs`, `pnk/pnk.rs`);
//! Rust has none yet, so its imports load as an incomplete module whose
//! calls go unchecked.

use std::collections::BTreeMap;
use std::fs::{self, read_to_string};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};

use super::{c, pnk, ForeignLang, ForeignModule, ForeignModules};
use crate::ast::PdProgram;
use crate::error::{format_errors, Diagnostic};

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
/// module's identity (see [`ForeignModules`]). The two coincide in tests,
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

/// Load every file the programs import, once per distinct file, recording
/// on each `Import` the normalised path it resolved to. `include` joins the
/// C readers' include path.
///
/// # Errors
///
/// A missing or unreadable file, or one its reader rejects, reported at the
/// `import` that names it.
pub fn load(dir: &Path, include: &Path, programs: &mut [PdProgram]) -> Result<ForeignModules> {
    let includes = [include.to_path_buf()];
    let mut modules = ForeignModules::new();
    for pd in programs {
        let file = pd.program.filename.clone();
        for import in &mut pd.program.imports {
            let written = import.path().to_path_buf();
            let span = import.span().clone();
            let report = |msg: String| {
                let mut diag = Diagnostic::at(msg, span.clone(), file.clone());
                diag.resolve_source();
                anyhow!("{}", format_errors(&[diag], &file))
            };
            let source = read_to_string(dir.join(&written)).map_err(|err| {
                report(format!(
                    "import \"{}\": cannot read the file: {err}",
                    written.display()
                ))
            })?;
            let (on_disk, path) = resolve(dir, &written).map_err(|err| {
                report(format!(
                    "import \"{}\": cannot resolve the path: {err}",
                    written.display()
                ))
            })?;
            if !modules.contains(&path) {
                let module = parse(&source, &on_disk, path.clone(), import.lang(), &includes)
                    .map_err(|err| report(format!("import \"{}\": {err}", written.display())))?;
                modules.insert(module);
            }
            import.set_resolved(path);
        }
    }
    Ok(modules)
}

/// Where an import's file is, and its identity: the canonical path (`.`,
/// `..`, symlinks and on-disk casing resolved), and that path relative to
/// the canonical project directory — or absolute, for a file outside it.
fn resolve(dir: &Path, written: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let file = fs::canonicalize(dir.join(written))?;
    let root = fs::canonicalize(dir)?;
    let identity = file
        .strip_prefix(&root)
        .map_or_else(|_| file.clone(), Path::to_path_buf);
    Ok((file, identity))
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
