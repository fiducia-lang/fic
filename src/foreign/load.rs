//! Loading imports: every file the programs import is read once, by its
//! language's [`Reader`], into the [`ForeignModules`] store, which records
//! the file each written path names. The AST is read, never written.
//!
//! A reader turns a file into its exported functions with their surface
//! signatures and each function's contract as written: the FFI spec. Each
//! language's reader lives in its directory (`c/clang.rs`, `pnk/pnk.rs`).

use std::fs::{self, read_to_string};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};

use super::{c, microkit, pnk, ForeignKind, ForeignLang, ForeignModule, ForeignModules};
use crate::ast::RawAst;
use crate::error::{format_errors, Diagnostic};

/// One foreign language's reader.
pub trait Reader {
    /// The exported functions of `src`. `file` is where it is on disk, so a
    /// C file's `#include "sibling.h"` resolves against its own directory;
    /// `path` is the module's identity (see [`ForeignModules`]); the two
    /// coincide in tests. `includes` join a C file's include path.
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

/// The reader for `lang`; `c` reads C.
fn reader(lang: ForeignLang, c: &c::Libclang) -> &dyn Reader {
    match lang {
        ForeignLang::C => c,
        ForeignLang::Pancake => &pnk::Pancake,
    }
}

/// Read one imported file with its language's [`Reader`].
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
    reader(lang, &c::Libclang::default()).read(src, file, path, includes)
}

/// Load every import of `rawast`'s programs, one libclang for all its C
/// files, then record each program's files ([`ForeignModules::bind`]). A C
/// file is read with the include path the image build compiles it with: the
/// project directory `dir`, then `include`.
///
/// # Errors
///
/// A missing or unreadable file, or one its reader rejects, reported at the
/// `import` that names it.
pub fn load(dir: &Path, include: &Path, rawast: &RawAst) -> Result<ForeignModules> {
    let includes = [dir.to_path_buf(), include.to_path_buf()];
    let c = c::Libclang::default();
    let mut modules = ForeignModules::new();
    let pds = rawast.system.protection_domains.iter();
    for (pd, program) in pds.zip(&rawast.programs) {
        let file = pd.fi.display().to_string();
        for import in &program.imports {
            let written = import.path.clone();
            let span = import.span.clone();
            let report = |msg: String| {
                let mut diag = Diagnostic::at(msg, span.clone(), file.clone());
                diag.resolve_source();
                anyhow!("{}", format_errors(&[diag], &file))
            };
            let Some(kind) = ForeignKind::of(&written) else {
                return Err(report(format!(
                    "import \"{}\": not a C or Pancake file",
                    written.display()
                )));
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
            let id = if let Some(id) = modules.module(&path) {
                id
            } else {
                no_microkit(dir, &written, kind, &source)?;
                let module = reader(kind.lang(), &c)
                    .read(&source, &on_disk, path.clone(), &includes)
                    .map_err(|err| report(format!("import \"{}\": {err}", written.display())))?;
                modules.insert(module)
            };
            modules.record(written, id);
        }
    }
    modules.bind(rawast);
    Ok(modules)
}

/// Foreign code may not use Microkit ([`microkit::first_use`]): the file
/// `written` scanned, and the C the image links beside it (a header's
/// paired source, a Pancake file's shims).
///
/// # Errors
///
/// The first use, reported in its file.
fn no_microkit(dir: &Path, written: &Path, kind: ForeignKind, source: &str) -> Result<()> {
    let mut files = vec![(written.to_path_buf(), source.to_owned(), kind.lang())];
    let paired = match kind {
        ForeignKind::CHeader => Some(c::source_for_header(dir, written)),
        ForeignKind::Pancake => Some(written.with_extension("c")),
        ForeignKind::CSource => None,
    };
    if let Some(paired) = paired {
        if let Ok(text) = read_to_string(dir.join(&paired)) {
            files.push((paired, text, ForeignLang::C));
        }
    }
    for (path, text, lang) in files {
        if let Some((span, what)) = microkit::first_use(&text, lang) {
            let diag = Diagnostic::new(
                format!(
                    "foreign code may not use Microkit (`{what}`): channels, IRQs and output \
                     belong in the .fi"
                ),
                span,
                text,
            );
            return Err(anyhow!(
                "{}",
                format_errors(&[diag], &path.display().to_string())
            ));
        }
    }
    Ok(())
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
    fn pancake_is_read_without_a_toolchain() {
        let m = parse(
            "export fun 1 f(1 x) { return x; }",
            Path::new("d.pnk"),
            PathBuf::from("d.pnk"),
            ForeignLang::Pancake,
            &[],
        )
        .unwrap();
        assert_eq!(m.exports.len(), 1);
        assert_eq!(m.lang(), ForeignLang::Pancake);
    }
}
