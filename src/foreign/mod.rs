//! Foreign declarations: the functions a program can call through an
//! `import "file" as alias;` (#349), and the readers that produce them from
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
//! | `.pnk`    | Pancake  | [`pnk`]: a scanner, no toolchain (contracts in `pnk::contract`) | `export fun` (≤ 4 word arguments, one word return), with its `/@ … @/` annotations |
//! | `.rs`     | Rust     | [`rust`]: none yet (`complete == false`)                | — |
//!
//! Calling convention, layout, symbol location and any runtime set-up
//! (Pancake's heap initialisation) are the backend's concern, not this
//! module's. What a contract *means* is the contract language's
//! (`pnk::contract` reads Viper, `c::acsl` lowers Frama-C's ACSL); this
//! module keeps what the reader found, in a [`ForeignContract`] beside the
//! signature it belongs to.

pub mod c;
pub mod contract;
pub mod pnk;
pub mod rust;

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
/// are parsed, borrowed by the symbol table.
///
/// Keyed by the file's **normalised** project-relative path — canonicalised
/// (so `c/util.h`, `./c/util.h`, `c/../c/util.h` and, on a
/// case-insensitive filesystem, `C/Util.h` are one file) and then made
/// relative to the project directory again, so keys carry no machine-
/// specific prefix; a file outside the project keeps its canonical absolute
/// path. `BTreeMap` for deterministic iteration: diagnostics come out in
/// the same order on every run.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ForeignModules {
    modules: BTreeMap<PathBuf, ForeignModule>,
}

/// The store of a project that imports nothing.
static NONE: ForeignModules = ForeignModules {
    modules: BTreeMap::new(),
};

impl ForeignModules {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The empty store, borrowed for as long as needed: a symbol table built
    /// over it borrows it for its whole life, so a temporary won't do.
    pub fn none() -> &'static ForeignModules {
        &NONE
    }

    /// Add a loaded module under its (normalised) path. A second module for
    /// the same path is ignored: the file was read once and this is that
    /// reading.
    pub fn insert(&mut self, module: ForeignModule) {
        self.modules.entry(module.path.clone()).or_insert(module);
    }

    /// The module loaded from `path` (normalised), if any.
    pub fn get(&self, path: &Path) -> Option<&ForeignModule> {
        self.modules.get(path)
    }

    /// Whether a module has been loaded from `path` (normalised).
    pub fn contains(&self, path: &Path) -> bool {
        self.modules.contains_key(path)
    }

    /// Every loaded module, in path order.
    pub fn iter(&self) -> impl Iterator<Item = &ForeignModule> {
        self.modules.values()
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
    /// `.rs`
    Rust,
    /// `.pnk`
    Pancake,
}

impl fmt::Display for ForeignLang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ForeignLang::C => "C",
            ForeignLang::Rust => "Rust",
            ForeignLang::Pancake => "Pancake",
        })
    }
}

/// One imported file and the functions it exports. Shared by every program
/// that imports the same file: it is read and parsed once, into
/// [`ForeignModules`].
#[derive(Debug, Clone, Serialize)]
pub struct ForeignModule {
    /// The file's identity: its normalised project-relative path (see
    /// [`ForeignModules`]) — the key it is stored under, and what an
    /// [`Import`](crate::ast::Import) resolves to.
    pub path: PathBuf,
    /// Source language, from the extension.
    pub lang: ForeignLang,
    /// Exported functions, in source order; first declaration of a name wins.
    /// The FFI surface, in source order: the exported functions `symtab`
    /// resolves `alias.f` against and the backends call.
    pub ffi: Vec<ForeignFn>,
    /// What the file says about its functions, by name: Pancake records
    /// every export (its purity analysis is a finding too); C only the
    /// annotated ones.
    pub contracts: BTreeMap<String, ForeignContract>,
    /// `false` while fic has no reader for this language: the alias is still
    /// a declaration, but nothing can be said about the functions behind it,
    /// so call sites are not checked against `ffi`.
    pub complete: bool,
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

/// What the imported file says about one function, in the language it said
/// it: the verifier side of a [`ForeignFn`], kept apart from the signature
/// because no backend reads it and no contract reader needs the signature's
/// types.
#[derive(Debug, Clone, Serialize)]
pub struct ForeignContract {
    /// The contract as the reader found it.
    pub source: ContractSource,
    /// Why calling the function has a side effect, when the reader found
    /// one: an FFI call, a store, a shared-memory access, an exception, a
    /// global written — directly or through a callee (Pancake's body
    /// analysis). `None` when none was found, or when the reader does not
    /// look (C: purity is the `assigns` clause's, read by `c::acsl`).
    pub impurity: Option<String>,
}

/// A contract in its own language.
#[derive(Debug, Clone, Serialize)]
pub enum ContractSource {
    /// Pancake: the leading `/@ … @/` blocks, verbatim, in source order —
    /// `pnk::contract` parses them.
    Viper(Vec<Annotation>),
    /// C: Frama-C's typed specification — `c::acsl` lowers it.
    Acsl(c::acsl::FnSpec),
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

impl fmt::Display for ForeignType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ForeignType::Void => f.write_str("void"),
            ForeignType::Scalar(s) => f.write_str(s),
            ForeignType::Pointer(inner) => write!(f, "{inner}*"),
            ForeignType::Struct(name) => write!(f, "struct {name}"),
            ForeignType::Word => f.write_str("word"),
        }
    }
}

impl fmt::Display for ForeignFn {
    /// `ret name(param, param, ...)` — a C-style prototype, for diagnostics.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}(", self.ret, self.name)?;
        for (i, p) in self.params.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", p.ty)?;
            if let Some(name) = &p.name {
                write!(f, " {name}")?;
            }
        }
        if self.variadic {
            if !self.params.is_empty() {
                f.write_str(", ")?;
            }
            f.write_str("...")?;
        }
        f.write_str(")")
    }
}

/// Read the exported functions of an imported file.
///
/// `file` is where the source actually is on disk (what the C reader
/// hands libclang, so a quoted `#include "sibling.h"` resolves against the
/// file's own directory); `path` is the module's identity — its normalised
/// project-relative path, see [`ForeignModules`].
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
        ForeignLang::Pancake => Ok(pnk::read(src, path)),
        ForeignLang::Rust => Ok(rust::read(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prototype_display() {
        let func = ForeignFn {
            name: "o2d_push".into(),
            params: vec![
                ForeignParam {
                    name: Some("payload".into()),
                    ty: ForeignType::Pointer(Box::new(ForeignType::Void)),
                },
                ForeignParam {
                    name: None,
                    ty: ForeignType::Scalar("uint16_t".into()),
                },
            ],
            ret: ForeignType::Void,
            variadic: true,
            span: 0..0,
        };
        assert_eq!(
            func.to_string(),
            "void o2d_push(void* payload, uint16_t, ...)"
        );
        assert_eq!(
            ForeignType::Struct("Slot".into()).to_string(),
            "struct Slot"
        );
        assert_eq!(ForeignLang::Pancake.to_string(), "Pancake");
    }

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
        )
        .unwrap();
        assert!(m.complete);
        assert_eq!(m.ffi.len(), 1);
        assert_eq!(m.lang, ForeignLang::Pancake);
    }
}
