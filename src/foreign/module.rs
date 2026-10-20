//! The shared types of `foreign/`: the loaded-modules store and what each
//! imported file is read into — its exported functions with their surface
//! signatures, and each function's contract as the reader found it.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The foreign files a project has loaded, one [`ForeignModule`] per
/// distinct file — the *loaded-modules store*, not part of the AST.
///
/// An `import` is an AST item of the program that writes it
/// ([`Import`](crate::ast::Import)); what the imported file *contains* is
/// shared by every program that imports it, so it lives here, beside the
/// [`Fiducia`](crate::ast::Fiducia) AST rather than inside it — the split
/// every compiler that reads foreign declarations makes (rustc's `CStore`
/// beside `ast::Crate`, Swift's `ASTContext` loaded modules beside the
/// `SourceFile`s, GHC's `HscEnv`). Built by the driver after all programs
/// are parsed, and taken over by `rast`, which keys each file by its
/// `ModuleId`.
///
/// Keyed by the file's **normalised** project-relative path — canonicalised
/// (so `c/util.h`, `./c/util.h`, `c/../c/util.h` and, on a
/// case-insensitive filesystem, `C/Util.h` are one file) and then made
/// relative to the project directory again, so keys carry no machine-
/// specific prefix; a file outside the project keeps its canonical absolute
/// path.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ForeignModules {
    modules: BTreeMap<PathBuf, ForeignModule>,
    /// Each path an `import` is written with, to the identity of the file it
    /// names; a module's own identity names it too.
    written: BTreeMap<PathBuf, PathBuf>,
}

impl ForeignModules {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a loaded module under its (normalised) path, which also names it
    /// as written. A second module for the same path is ignored: the file
    /// was read once and this is that reading.
    pub fn insert(&mut self, module: ForeignModule) {
        let path = module.path.clone();
        self.written
            .entry(path.clone())
            .or_insert_with(|| path.clone());
        self.modules.entry(path).or_insert(module);
    }

    /// Record that an import written as `written` names the file `identity`
    /// (normalised): what [`identity`](Self::identity) answers.
    pub fn record(&mut self, written: PathBuf, identity: PathBuf) {
        self.written.insert(written, identity);
    }

    /// The identity of the file an import written as `written` names, once
    /// the driver has loaded it; `None` if it has not.
    pub fn identity(&self, written: &Path) -> Option<&Path> {
        self.written.get(written).map(PathBuf::as_path)
    }

    /// The module loaded from `path` (normalised), if any, taken out of
    /// the store.
    pub fn take(&mut self, path: &Path) -> Option<ForeignModule> {
        self.modules.remove(path)
    }

    /// Whether a module has been loaded from `path` (normalised).
    pub fn contains(&self, path: &Path) -> bool {
        self.modules.contains_key(path)
    }

    /// Number of loaded modules.
    pub fn len(&self) -> usize {
        self.modules.len()
    }

    /// Whether nothing has been loaded.
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}

/// The language an imported file is written in — decided by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ForeignLang {
    /// `.c` / `.h`
    C,
    /// `.pnk`
    Pancake,
}

impl fmt::Display for ForeignLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ForeignLang::C => "C",
            ForeignLang::Pancake => "Pancake",
        })
    }
}

/// What an imported file is, decided from its extension in one place
/// (the front end, as it binds a program's imports): its language, and for
/// C whether it is a header (a separately compiled driver, its `.c` linked
/// beside the unit) or a source (inlined into the unit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ForeignKind {
    /// `.h`
    CHeader,
    /// `.c`
    CSource,
    /// `.pnk`
    Pancake,
}

impl ForeignKind {
    /// The kind of the file at `path`, by its extension; `None` for a file
    /// fic cannot read.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        match path.extension().and_then(|e| e.to_str()) {
            Some("h") => Some(Self::CHeader),
            Some("c") => Some(Self::CSource),
            Some("pnk") => Some(Self::Pancake),
            _ => None,
        }
    }

    /// The file's language.
    #[must_use]
    pub fn lang(self) -> ForeignLang {
        match self {
            Self::CHeader | Self::CSource => ForeignLang::C,
            Self::Pancake => ForeignLang::Pancake,
        }
    }

    /// Whether the file is a C header.
    #[must_use]
    pub fn header(self) -> bool {
        self == Self::CHeader
    }
}

/// One imported file and the functions it exports. Shared by every program
/// that imports the same file: it is read and parsed once, into
/// [`ForeignModules`], then held by `rast`.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignModule {
    /// The file's identity: its normalised project-relative path (see
    /// [`ForeignModules`]) — the key it is stored under, and what an
    /// [`Import`](crate::ast::Import) resolves to.
    pub path: PathBuf,
    /// Where the file was read from on disk.
    pub file: PathBuf,
    /// The include path it was read with; a verifier reads it the same way.
    pub includes: Vec<PathBuf>,
    /// Source language, from the extension.
    pub lang: ForeignLang,
    /// The exported functions, in source order; the first declaration of a
    /// name wins. What `alias.f` resolves to, and what the backends call.
    pub ffi: Vec<ForeignFn>,
    /// Each function's contract as written, by name.
    pub contracts: BTreeMap<String, ForeignContract>,
}

/// A foreign function as the imported file declares it.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignFn {
    /// The symbol name — what a call site names after the alias.
    pub name: String,
    /// Parameters, in order.
    pub params: Vec<ForeignParam>,
    /// Return type ([`ForeignType::Void`] for a procedure).
    pub ret: ForeignType,
    /// Trailing `...` (C only).
    pub variadic: bool,
    /// Byte span of the declaration in the imported file (the module's
    /// `path` is the diagnostic filename).
    pub span: Range<usize>,
}

/// The verifier side of a [`ForeignFn`]: its contract as written, and why
/// it is impure. Lifted into the neutral IR at extraction.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignContract {
    /// The contract's blocks in source order: Pancake's `/@ … @/`, C's
    /// `/*@ … */` and `//@`.
    pub contracts: Vec<Annotation>,
    /// Why a call has a side effect, when the reader found one — an FFI
    /// call, a store, a shared-memory access, `raise`, a global written,
    /// directly or through a callee. `None` for a pure function, or a reader
    /// that does not look (C).
    pub impurity: Option<String>,
}

/// One verifier annotation of a foreign declaration, as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Annotation {
    /// The text inside the annotation delimiters, trimmed.
    pub text: String,
    /// Byte span of the whole annotation in the imported file.
    pub span: Range<usize>,
}

/// One parameter of a [`ForeignFn`]. The name is informational — C
/// prototypes may omit it (`int f(int)`).
#[derive(Debug, Clone, Serialize)]
pub struct ForeignParam {
    /// Parameter name, if the declaration gives one.
    pub name: Option<String>,
    /// Parameter type.
    pub ty: ForeignType,
}

/// A type at a C-ABI boundary, as spelled in the foreign language and
/// reduced to what fic can reason about. Qualifiers (`const`, `volatile`)
/// are dropped; they do not change the call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ForeignType {
    /// `void` — no value (return position only).
    Void,
    /// A scalar as spelled: `"int"`, `"unsigned int"`, `"uint8_t"`,
    /// `"bool"`, `"uintptr_t"`, Rust `"u32"`. Width and signedness are
    /// resolved by the type system, which knows the target.
    Scalar(String),
    /// A pointer to the given type (`const uint8_t *` → `Pointer(Scalar("uint8_t"))`).
    Pointer(Box<ForeignType>),
    /// A struct by name, by value (`struct Slot`, Rust `#[repr(C)] Slot`).
    Struct(String),
    /// A Pancake machine word (the only argument/return shape an
    /// `export fun` may use).
    Word,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_display() {
        assert_eq!(ForeignLang::Pancake.to_string(), "Pancake");
    }
}
