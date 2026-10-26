//! The shared types of `foreign/`: the loaded-modules store and what each
//! imported file is read into — its exported functions with their surface
//! signatures, and each function's contract as the reader found it.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::ast::Fiducia;
use crate::base::{FfnId, IdVec, ModuleId, PdId};

/// The foreign files a project has loaded, one [`ForeignModule`] per
/// distinct file — the *loaded-modules store*, not part of the AST.
///
/// An `import` is an AST item of the program that writes it
/// ([`Import`](crate::ast::Import)); what the imported file *contains* is
/// shared by every program that imports it, so it lives here, beside the
/// [`Fiducia`] AST rather than inside it — the split
/// every compiler that reads foreign declarations makes (rustc's `CStore`
/// beside `ast::Crate`, Swift's `ASTContext` loaded modules beside the
/// `SourceFile`s, GHC's `HscEnv`). Built by the driver after all programs
/// are parsed, each file numbered by its `ModuleId`. `rast` resolves a
/// call through an import's alias to a function of that file and records
/// where each called function is, by its `FfnId` (`ffis`); the backends
/// read the files, the called functions and each program's links here.
///
/// A file's identity is its **normalised** project-relative path — canonicalised
/// (so `c/util.h`, `./c/util.h`, `c/../c/util.h` and, on a
/// case-insensitive filesystem, `C/Util.h` are one file) and then made
/// relative to the project directory again, so keys carry no machine-
/// specific prefix; a file outside the project keeps its canonical absolute
/// path.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ForeignModules {
    /// Each file, once, numbered in the order it was first read.
    pub modules: IdVec<ModuleId, ForeignModule>,
    /// Each program's imported files, by its protection domain, in import
    /// order: what its image links.
    pub links: IdVec<PdId, Vec<Link>>,
    /// Where each function some program calls is, by the id `rast` gave
    /// it.
    pub ffis: IdVec<FfnId, ForeignFnRef>,
    /// Each file's identity, and each path an `import` is written with, to
    /// the file it names.
    ids: BTreeMap<PathBuf, ModuleId>,
}

impl ForeignModules {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a loaded module under its (normalised) path, which also names it
    /// as written; returns its id. A second module for the same path is
    /// ignored, and the first one's id returned.
    pub fn insert(&mut self, module: ForeignModule) -> ModuleId {
        if let Some(&id) = self.ids.get(&module.path) {
            return id;
        }
        let path = module.path.clone();
        let id = self.modules.push(module);
        self.ids.insert(path, id);
        id
    }

    /// Record that an import written as `written` names the file `id`.
    pub fn record(&mut self, written: PathBuf, id: ModuleId) {
        self.ids.insert(written, id);
    }

    /// The file an import written as `written`, or a file's identity, names,
    /// once it has been loaded.
    pub fn module(&self, written: &Path) -> Option<ModuleId> {
        self.ids.get(written).copied()
    }

    /// Record each program's imported files, by its position among
    /// `fiducia`'s programs (its protection domain's id once bound), each
    /// as its first import of the file writes it; an import whose file was
    /// not loaded is left out.
    pub fn bind(&mut self, fiducia: &Fiducia) {
        self.links = fiducia
            .programs
            .iter()
            .map(|p| {
                let mut files: Vec<Link> = Vec::new();
                for i in &p.imports {
                    let (Some(module), Some(kind)) =
                        (self.module(&i.path), ForeignKind::of(&i.path))
                    else {
                        continue;
                    };
                    if !files.iter().any(|l| l.module == module) {
                        files.push(Link {
                            module,
                            path: i.path.clone(),
                            kind,
                        });
                    }
                }
                files
            })
            .collect();
    }

    /// The called function `f`: its file, and its declaration there.
    #[must_use]
    pub fn function(&self, f: FfnId) -> (&ForeignModule, &ForeignFn) {
        let ForeignFnRef { module, index } = self.ffis[f];
        let module = &self.modules[module];
        (module, &module.exports[index as usize])
    }

    /// The files program `pd` imports; none for a program the store did not
    /// link.
    #[must_use]
    pub fn linked(&self, pd: PdId) -> &[Link] {
        self.links.get(pd).map_or(&[], Vec::as_slice)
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

/// Where a foreign function is: its file, and its position among that
/// file's exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ForeignFnRef {
    /// The file.
    pub module: ModuleId,
    /// Index into the file's [`exports`](ForeignModule::exports).
    pub index: u32,
}

/// A file a program imports, as its first import of it writes it.
#[derive(Debug, Clone, Serialize)]
pub struct Link {
    /// The file.
    pub module: ModuleId,
    /// Its path as written, relative to the project.
    pub path: PathBuf,
    /// What it is, from the written path's extension.
    pub kind: ForeignKind,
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
/// [`ForeignModules`], which keeps it.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignModule {
    /// The file's identity: its normalised project-relative path (see
    /// [`ForeignModules`]), what an [`Import`](crate::ast::Import) resolves
    /// to.
    pub path: PathBuf,
    /// Where the file was read from on disk.
    pub file: PathBuf,
    /// The include path it was read with; a verifier reads it the same way.
    pub includes: Vec<PathBuf>,
    /// What the file is, from its extension: its language, and for C
    /// whether it is a header.
    pub kind: ForeignKind,
    /// Every function the file exports, in source order; the first
    /// declaration of a name wins.
    pub exports: Vec<ForeignFn>,
    /// Each function's contract as written, by name.
    pub contracts: BTreeMap<String, ForeignContract>,
}

impl ForeignModule {
    /// The file's language.
    #[must_use]
    pub fn lang(&self) -> ForeignLang {
        self.kind.lang()
    }

    /// The export named `name`, if the file has one.
    #[must_use]
    pub fn export(&self, name: &str) -> Option<&ForeignFn> {
        self.exports.iter().find(|f| f.name == name)
    }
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
    use crate::base::Idx;

    #[test]
    fn lang_display() {
        assert_eq!(ForeignLang::Pancake.to_string(), "Pancake");
    }

    #[test]
    fn each_program_links_every_file_it_imports_once() {
        use crate::foreign::parse;
        use crate::rast::env::ast_of;

        let fiducia = ast_of(
            "ProtectionDomain a(1);\nProtectionDomain b(2);",
            &[
                (
                    "a",
                    "import \"x.pnk\" as x;\nimport \"y.pnk\" as y;\nimport \"x.pnk\" as z;",
                ),
                ("b", "import \"y.pnk\" as y;\nimport \"gone.pnk\" as g;"),
            ],
        );
        let mut foreign = ForeignModules::new();
        for path in ["x.pnk", "y.pnk"] {
            let src = "export fun 1 f() { return 0; }";
            let m = parse(src, Path::new(path), path.into(), ForeignLang::Pancake, &[]);
            foreign.insert(m.expect("reads"));
        }
        foreign.bind(&fiducia);
        let (x, y) = (ModuleId::new(0), ModuleId::new(1));
        // Nothing is called: each import still links its file, once.
        let modules = |pd| -> Vec<ModuleId> {
            foreign
                .linked(PdId::new(pd))
                .iter()
                .map(|l| l.module)
                .collect()
        };
        assert_eq!(modules(0), [x, y]);
        // A file never read is left out.
        assert_eq!(modules(1), [y]);
        assert!(foreign.linked(PdId::new(2)).is_empty());
    }
}
