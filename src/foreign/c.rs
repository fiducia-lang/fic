//! The C reader: the exported functions of an imported `.h`/`.c`.
//!
//! Embeds libclang (the `clang`/`clang-sys` crates, `runtime` feature) and
//! walks its real AST, the same architecture Zig's `@cImport`, D's
//! `ImportC`, and Swift's `ClangImporter` use — translate with a real C
//! front end, then apply fic's own rules over the result. libclang is
//! loaded lazily, the first time a project actually imports a `.h`/`.c`
//! file: a project with none never needs it installed, and a missing
//! libclang at that point is a clean [`Diagnostic`], not a panic.
//!
//! Every top-level, non-`static`, non-`inline` function declared **in the
//! imported file itself** (not pulled in from a successfully-resolved
//! `#include`) is exported — the same rule bindgen applies, because such
//! functions have no linkable symbol. The first declaration of a name wins,
//! so a prototype and its definition in one `.c` count once.
//!
//! An unresolved `#include` (the project's own not-yet-generated
//! `<project>_types.h`, an SDK header fic doesn't know the path to) is
//! **not** treated as failure: Clang reports it and recovers, forward-
//! declaring any tag type (`struct`/`enum`) referenced afterwards as
//! opaque, so every function whose signature doesn't depend on an
//! unresolved *typedef* still reads correctly (checked against all of
//! fic's own demo headers). No `-I` search path is passed yet; add one if
//! a real signature ever needs it.
//!
//! Types are kept as spelled, not canonicalised: `unsigned int` →
//! `Scalar("unsigned int")`, `uint8_t` → `Scalar("uint8_t")`, `const
//! uint8_t *` → `Pointer(Scalar("uint8_t"))`, `struct Slot` →
//! `Struct("Slot")`, `void` → `Void`. A typedef'd pointer (e.g. a function-
//! pointer typedef) stays an opaque `Scalar` under its typedef name — fic
//! does not model function-pointer signatures. An `enum` lowers to its
//! underlying integer type (`enum Kind : unsigned` → `Scalar("unsigned")`,
//! `int` if unspecified) since C has no separate enum representation at
//! the ABI boundary. `const`/`volatile`/`restrict` are dropped; an array
//! parameter decays to a pointer (C's own parameter-type-adjustment rule,
//! so this is libclang's answer already, not something this reader does).
//!
//! [`Diagnostic`]: crate::error::Diagnostic

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use clang::{Clang, Entity, EntityKind, Index, StorageClass, Type, TypeKind, Unsaved};

use anyhow::{anyhow, Result};

use super::contract::{ContractTable, PdContracts};
use super::{
    ContractSource, ForeignContract, ForeignFn, ForeignLang, ForeignModule, ForeignParam,
    ForeignType,
};
use crate::ast::{Import, Program};
use crate::symtab::SymbolTable;

pub mod acsl;
pub mod framac;

/// libclang permits only one live `Clang` instance per **process**, not per
/// thread (`Clang` is deliberately `!Send`/`!Sync`, so it can't itself be
/// shared across threads — this lock instead serialises the *time windows*
/// in which each call's instance is alive, which is all the guarantee needs).
/// Real usage (`main::parse_imports`) is single-threaded and never contends;
/// this only matters under `cargo test`'s parallel harness.
static CLANG_SLOT: Mutex<()> = Mutex::new(());

/// The first libclang load failure, if any — see `parse`.
static LOAD_FAILURE: OnceLock<String> = OnceLock::new();

/// libclang, driven directly (not through the `clang` executable), does not
/// know where Clang's own bundled headers live — without `-resource-dir`,
/// even `<stdint.h>`/`<stdbool.h>` fail to resolve, silently folding every
/// fixed-width type to `int` via Clang's error-recovery default.
///
/// Found once per process, next to the libclang that is already loaded:
/// every LLVM layout puts them at `<libdir>/clang/<major>` beside
/// `libclang.{so,dylib}` (Homebrew, nixpkgs, Debian's `/usr/lib/llvm-NN/`),
/// so no process needs spawning — `clang -print-resource-dir` costs ~30 ms
/// per run, most of a `fic --check`. That spawn is the fallback for a
/// libclang found somewhere without the `clang/` tree beside it (a distro
/// symlink under `/usr/lib/<triple>/`); absent both, parsing still
/// proceeds, just without those headers resolving. Call after `Clang::new()`.
fn resource_dir() -> Option<&'static str> {
    static DIR: OnceLock<Option<String>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = resource_dir_beside_libclang().or_else(|| {
            Command::new("clang")
                .arg("-print-resource-dir")
                .output()
                .ok()
                .filter(|out| out.status.success())
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .map(|s| s.trim().to_string())
        });
        if dir.is_none() {
            eprintln!(
                "warning: cannot locate Clang's bundled headers (no `clang/` tree \
                 beside the loaded libclang, no `clang` on PATH); `<stdint.h>` \
                 and friends will not resolve in imported C files, and their \
                 types will read as `int`"
            );
        }
        dir
    })
    .as_deref()
}

/// `<libdir>/clang/<major>` for the loaded libclang, if that directory
/// exists — `<major>` from `clang_getClangVersion` ("... version 22.1.8"),
/// falling back to the single versioned directory present.
fn resource_dir_beside_libclang() -> Option<String> {
    let lib = clang_sys::get_library()?;
    let libdir = lib.path().canonicalize().ok()?.parent()?.to_path_buf();
    let tree = libdir.join("clang");
    let major = clang::get_version()
        .split("version ")
        .nth(1)
        .and_then(|v| v.split('.').next())
        .map(str::to_owned);
    let candidate = major
        .map(|m| tree.join(m))
        .filter(|d| d.join("include").is_dir());
    let candidate = candidate.or_else(|| {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&tree)
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|d| d.join("include").is_dir())
            .collect();
        dirs.sort();
        dirs.pop()
    })?;
    Some(candidate.to_string_lossy().into_owned())
}

/// Read the exported functions of a C file.
///
/// `file` is where the source actually is on disk — what libclang is told,
/// so a quoted `#include "sibling.h"` resolves against the file's own
/// directory whatever the process's working directory is. `path` is the
/// module's identity (its normalised project-relative path, see
/// [`ForeignModules`](crate::foreign::ForeignModules)); the two coincide in
/// tests, never in the driver. `includes` are where generated headers are,
/// for Frama-C.
///
/// # Errors
///
/// If libclang cannot be loaded (not installed, or not found on
/// `LIBCLANG_PATH`), a message suitable for a
/// [`Diagnostic`](crate::error::Diagnostic) at the `import` site.
pub(super) fn read(
    src: &str,
    file: &Path,
    path: PathBuf,
    includes: &[PathBuf],
) -> Result<ForeignModule, String> {
    let _guard = CLANG_SLOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // `Clang::new()` claims its process-wide slot *before* loading libclang
    // and never releases it when the load fails, so every later call would
    // report "an instance of `Clang` already exists" instead of the real
    // reason. Remember the first failure and keep reporting that one — it
    // matters for a long-lived process like fic-lsp.
    let clang = match Clang::new() {
        Ok(clang) => clang,
        Err(err) => return Err(LOAD_FAILURE.get_or_init(|| err).clone()),
    };
    // ACSL, when there is any: Clang drops the annotations with the rest of
    // the comments, so Frama-C reads them instead. A file with no `/*@`
    // never invokes it, and a failure loses only the contracts — the
    // signatures, and the build, are unaffected.
    let acsl_contracts = if framac::has_annotations(src) {
        framac::contracts(file, includes).unwrap_or_else(|e| {
            eprintln!(
                "warning: {}: ACSL present but Frama-C could not read it ({e}); \
                 calls into this file stay opaque in the model",
                file.display()
            );
            HashMap::new()
        })
    } else {
        HashMap::new()
    };

    let index = Index::new(&clang, false, false);
    let unsaved = [Unsaved::new(file, src)];
    let mut args = vec!["-x".to_string(), "c".to_string()];
    if let Some(dir) = resource_dir() {
        args.push(format!("-resource-dir={dir}"));
    }
    let tu = index
        .parser(file)
        .arguments(&args)
        .unsaved(&unsaved)
        .parse()
        .map_err(|err| format!("libclang could not parse \"{}\": {err}", path.display()))?;

    let mut ffi: Vec<ForeignFn> = Vec::new();
    for entity in tu.get_entity().get_children() {
        // `Entity::is_in_main_file()` is built on the declaration's *range*,
        // whose start is a spelling location — wrong the moment the return
        // type is a macro (`bool` from `<stdbool.h>`), since the spelling
        // location then points at the macro's definition site, not its use.
        // The cursor's own `get_location()` doesn't have this problem.
        let in_main_file = entity.get_location().is_some_and(|l| l.is_in_main_file());
        if entity.get_kind() != EntityKind::FunctionDecl || !in_main_file {
            continue;
        }
        let Some(name) = entity.get_name() else {
            continue;
        };
        if ffi.iter().any(|f| f.name == name) {
            continue; // first declaration of a name wins
        }
        if entity.get_storage_class() == Some(StorageClass::Static) || entity.is_inline_function() {
            continue; // static / inline: no linkable symbol
        }

        let Some(ret) = entity
            .get_result_type()
            .map_or(Some(ForeignType::Void), |t| foreign_type(&t))
        else {
            continue; // a return type this reader can't classify: skip, best-effort
        };
        let Some(params) = entity
            .get_arguments()
            .unwrap_or_default()
            .iter()
            .map(|p| {
                let ty = p.get_type().and_then(|t| foreign_type(&t))?;
                Some(ForeignParam {
                    name: p.get_name(),
                    ty,
                })
            })
            .collect::<Option<Vec<_>>>()
        else {
            continue; // a parameter type this reader can't classify: skip
        };

        let span = declarator_span(src, &entity);
        ffi.push(ForeignFn {
            name,
            params,
            ret,
            variadic: entity.is_variadic(),
            span,
        });
    }

    // Frama-C reports every function; only the exported ones have contracts.
    let mut acsl_contracts = acsl_contracts;
    let contracts = ffi
        .iter()
        .filter_map(|f| {
            let spec = acsl_contracts.remove(&f.name)?;
            Some((
                f.name.clone(),
                ForeignContract {
                    source: ContractSource::Acsl(spec),
                    impurity: None,
                },
            ))
        })
        .collect();

    Ok(ForeignModule {
        path,
        lang: ForeignLang::C,
        ffi,
        contracts,
        complete: true,
    })
}

/// The `.c`/`.h` imports of a program, in import order: `(alias, path)`.
pub fn c_imports(program: &Program) -> Vec<(&str, &Path)> {
    program
        .imports
        .iter()
        .filter_map(|i| match i {
            Import::CFile { path, alias, .. } | Import::CHeader { path, alias, .. } => {
                Some((alias.as_str(), path.as_path()))
            }
            _ => None,
        })
        .collect()
}

/// Read every ACSL contract a project's C imports declare.
///
/// The counterpart of `foreign::pnk::contracts`. A function with no
/// annotations yields a contract with no clauses — harmless, and it keeps
/// the table's shape uniform — so the model declares a function only where
/// there is something to say.
///
/// # Errors
///
/// A clause outside fic's subset, or an identifier that is neither a
/// parameter nor a `.fis` constant.
pub fn contracts(table: &SymbolTable<'_>) -> Result<ContractTable> {
    let consts: Vec<&str> = table
        .system()
        .consts
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    let mut out = ContractTable::default();
    for (pd, scope) in table.programs() {
        let program = scope.program().ast();
        let mut pd_contracts = PdContracts::default();
        let mut any = false;
        for (alias, _) in c_imports(program) {
            // A file that could not be read was reported by the driver.
            let Some(foreign) = scope.foreign_scope(alias) else {
                continue;
            };
            let module = foreign.module();
            let mut functions = HashMap::new();
            for (name, contract) in &module.contracts {
                let (Some(f), ContractSource::Acsl(spec)) = (
                    module.ffi.iter().find(|f| &f.name == name),
                    &contract.source,
                ) else {
                    continue;
                };
                let contract = acsl::from_foreign(f, spec, &consts).map_err(|e| {
                    anyhow!(
                        "{}: ACSL contract error in \"{}\": {e}",
                        program.filename,
                        module.path.display()
                    )
                })?;
                functions.insert(name.clone(), contract);
            }
            if !functions.is_empty() {
                any = true;
                pd_contracts.insert_alias(alias.to_owned(), functions);
            }
        }
        if any {
            out.insert_pd(pd.to_owned(), pd_contracts);
        }
    }
    Ok(out)
}

/// A libclang [`Type`] reduced to a [`ForeignType`], as spelled. `None`
/// means this reader has no representation for it (an anonymous struct/
/// enum with no tag, an unexposed dependent type); the caller skips the
/// whole function rather than guess.
///
/// A typedef'd name (`uint8_t`, a function-pointer typedef) stays an opaque
/// `Scalar` under its own spelling — the surface-signature design (#349) —
/// while `struct`/`union`/`enum` uses and raw pointers/arrays are
/// classified structurally.
fn foreign_type(ty: &Type<'_>) -> Option<ForeignType> {
    // Classify by the type's *declaration* first, not its `TypeKind` — the
    // kind libclang reports for a plain typedef reference (`uint16_t`,
    // `cb_t`) is not stable across LLVM releases: LLVM 22 reports
    // `Typedef`, LLVM 21 reports `Elaborated` for the identical AST (found
    // running this reader's own tests under nixpkgs' clang, a different
    // release than the one this was first written against — see #349).
    // `get_declaration()` sidesteps the whole `TypeKind` sugar question: a
    // typedef, struct, union or enum *use* always resolves to its
    // declaration regardless of which sugar node libclang wrapped it in
    // that release, while a pointer, array or plain builtin has no
    // declaration and falls through to the `TypeKind` match below.
    if let Some(decl) = ty.get_declaration() {
        return Some(match decl.get_kind() {
            EntityKind::StructDecl | EntityKind::UnionDecl => ForeignType::Struct(decl.get_name()?),
            EntityKind::EnumDecl => {
                let underlying = decl.get_enum_underlying_type();
                ForeignType::Scalar(
                    underlying.map_or_else(|| "int".to_string(), |u| u.get_display_name()),
                )
            }
            // Typedef (including a typedef'd pointer, e.g. a function-
            // pointer typedef): stays an opaque scalar under its own name
            // — fic does not model function-pointer signatures.
            _ => ForeignType::Scalar(decl.get_name()?),
        });
    }
    Some(match ty.get_kind() {
        TypeKind::Void => ForeignType::Void,
        TypeKind::Pointer => ForeignType::Pointer(Box::new(foreign_type(&ty.get_pointee_type()?)?)),
        // A parameter declared with array syntax (`uint8_t buf[]`) keeps its
        // array sugar on `ParmVarDecl::get_type()` — unlike the function's
        // own prototype, which C already adjusts to a pointer — so this
        // reader applies the same array-to-pointer parameter adjustment by
        // hand (C11 §6.7.6.3p7), matching the old scanner's `[...]` → `*` rule.
        TypeKind::IncompleteArray
        | TypeKind::ConstantArray
        | TypeKind::VariableArray
        | TypeKind::DependentSizedArray => {
            ForeignType::Pointer(Box::new(foreign_type(&ty.get_element_type()?)?))
        }
        _ => ForeignType::Scalar(strip_qualifiers(&ty.get_display_name())),
    })
}

/// Qualifiers do not change the call (`const`/`volatile`/`restrict`), so
/// they are dropped from a scalar's spelling — libclang's `get_display_name`
/// includes them (`"const char"`, `"volatile uint8_t"`) where the old
/// hand-rolled scanner never did.
fn strip_qualifiers(spelling: &str) -> String {
    const QUALIFIER: &[&str] = &[
        "const",
        "volatile",
        "restrict",
        "__restrict",
        "__restrict__",
    ];
    spelling
        .split_whitespace()
        .filter(|w| !QUALIFIER.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The byte range covering just `ret name(params)`, stopping before the
/// trailing `;` or the function body — libclang's own declaration range
/// spans the whole body for a definition, which makes for a poor
/// diagnostic snippet, so this rescans from libclang's start offset for the
/// first top-level `;` or `{` (parameter lists never contain string/char
/// literals in C, so no lexing is needed to skip over one).
fn declarator_span(src: &str, entity: &Entity<'_>) -> std::ops::Range<usize> {
    // The *expansion* location: when the declaration starts with a macro
    // (`bool f(void)` — `bool` expands from `<stdbool.h>`), the spelling
    // location is an offset into the header that defines the macro, not
    // into `src`.
    let start = entity
        .get_range()
        .map_or(0, |r| {
            r.get_start().get_expansion_location().offset as usize
        })
        .min(src.len());
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b';' | b'{' if depth <= 0 => {
                while i > start && bytes[i - 1].is_ascii_whitespace() {
                    i -= 1;
                }
                return start..i;
            }
            _ => {}
        }
        i += 1;
    }
    start..bytes.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> ForeignModule {
        let path = PathBuf::from("c/test.h");
        super::read(src, &path, path.clone(), &[])
            .expect("libclang must be installed to run these tests — see LIBCLANG_PATH")
    }

    fn names(m: &ForeignModule) -> Vec<&str> {
        m.ffi.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn prototypes_from_a_demo_style_header() {
        let m = read(
            r#"
#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdbool.h>
#include <stdint.h>
#include "datadiode_types.h"

#define SLOT_HEADER ((uint32_t)sizeof(struct Slot))
#define MAX_INDEX 1024 /* 0x200000 region / SLOT_SIZE slots */

/* Set up. */
void dd_setup(void);
bool o2d_has_msg(void);
void o2d_push(volatile const void *payload, uint16_t len);
void dd_forward(struct Slot pkt);
volatile const void *d2i_payload(struct Slot m);
uint16_t d2i_current_len(void);
int foo_two_c(int);
int virtio_net_up(uintptr_t window_vaddr, unsigned nth, uintptr_t dma_vaddr, uintptr_t dma_paddr);
#endif
"#,
        );
        assert!(m.complete);
        assert_eq!(
            names(&m),
            [
                "dd_setup",
                "o2d_has_msg",
                "o2d_push",
                "dd_forward",
                "d2i_payload",
                "d2i_current_len",
                "foo_two_c",
                "virtio_net_up",
            ]
        );
        let push = &m.ffi[2];
        assert_eq!(push.ret, ForeignType::Void);
        assert_eq!(push.params.len(), 2);
        assert_eq!(
            push.params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );
        assert_eq!(push.params[0].name.as_deref(), Some("payload"));
        assert_eq!(push.params[1].ty, ForeignType::Scalar("uint16_t".into()));

        // `struct Slot` resolves even though its defining header
        // (`datadiode_types.h`) is unresolved: Clang forward-declares the
        // tag when it's first referenced.
        let forward = &m.ffi[3];
        assert_eq!(forward.params[0].ty, ForeignType::Struct("Slot".into()));

        let payload = &m.ffi[4];
        assert_eq!(
            payload.ret,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );

        let two = &m.ffi[6];
        assert_eq!(two.params[0].name, None);
        assert_eq!(two.params[0].ty, ForeignType::Scalar("int".into()));

        let up = &m.ffi[7];
        // libclang normalises the user's `unsigned` to its full spelling.
        assert_eq!(up.params[1].ty, ForeignType::Scalar("unsigned int".into()));
        assert_eq!(up.ret, ForeignType::Scalar("int".into()));
    }

    #[test]
    fn spans_cover_the_declarator_only() {
        let src = "int a(void);\n\nvoid b(int x) {\n  return;\n}\n";
        let m = read(src);
        assert_eq!(&src[m.ffi[0].span.clone()], "int a(void)");
        assert_eq!(&src[m.ffi[1].span.clone()], "void b(int x)");

        // A declaration that *starts* with a macro: the span must use the
        // expansion location (in `src`), not the spelling location (in
        // `<stdbool.h>`).
        let src = "#include <stdbool.h>\nbool ready(void);\n";
        let m = read(src);
        assert_eq!(&src[m.ffi[0].span.clone()], "bool ready(void)");
    }

    /// A quoted include resolves against the file's real directory, not the
    /// process's working directory or the module's identity path.
    #[test]
    fn sibling_includes_resolve_against_the_files_own_directory() {
        let dir = std::env::temp_dir().join(format!("fic-foreign-{}", std::process::id()));
        let c = dir.join("c");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("b.h"), "typedef unsigned short my_t;\n").unwrap();
        let src = "#include \"b.h\"\nmy_t f(my_t x);\n";
        std::fs::write(c.join("a.h"), src).unwrap();
        let m = super::read(src, &c.join("a.h"), PathBuf::from("c/a.h"), &[]).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            m.path,
            PathBuf::from("c/a.h"),
            "identity is the normalised path"
        );
        assert_eq!(m.ffi[0].params[0].ty, ForeignType::Scalar("my_t".into()));
        assert_eq!(m.ffi[0].ret, ForeignType::Scalar("my_t".into()));
    }

    #[test]
    fn definitions_count_once_and_statics_are_not_exported() {
        let m = read(
            r#"
static char hexchar(unsigned int v) { return "0123456789abcdef"[v & 0xf]; }
static inline int twice(int x) { return x * 2; }
inline int thrice(int x) { return x * 3; }
void puthex16(uint16_t x);
void puthex16(uint16_t x)
{
    for (int i = 0; i < 4; i++) { hexchar(x >> (12 - 4 * i)); }
}
void bar_lookup() {
    if (1) { /* } */ } else { char c = '}'; (void)c; }
}
int bar_three_c(int a) { return a; }
"#,
        );
        assert_eq!(names(&m), ["puthex16", "bar_lookup", "bar_three_c"]);
        assert!(m.ffi[1].params.is_empty());
    }

    #[test]
    fn variadic_pointer_qualifiers_and_arrays() {
        let m = read(
            "#include <stdint.h>\n\
             int eth_log(const char *fmt, ...);\n\
             void set_mac(uint8_t *dst, const uint8_t *src);\n\
             void fill(uint8_t buf[], unsigned long long n);\n\
             char *const *names(void);\n",
        );
        assert_eq!(names(&m), ["eth_log", "set_mac", "fill", "names"]);
        assert!(m.ffi[0].variadic);
        assert_eq!(
            m.ffi[0].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("char".into())))
        );
        assert_eq!(
            m.ffi[2].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("uint8_t".into())))
        );
        assert_eq!(
            m.ffi[2].params[1].ty,
            ForeignType::Scalar("unsigned long long".into())
        );
        assert_eq!(
            m.ffi[3].ret,
            ForeignType::Pointer(Box::new(ForeignType::Pointer(Box::new(
                ForeignType::Scalar("char".into())
            ))))
        );
    }

    /// Constructs the hand-rolled scanner couldn't handle at all — libclang
    /// gets every one of these right, a strict improvement (#349 follow-up).
    #[test]
    fn constructs_the_old_scanner_could_not_parse() {
        let m = read(
            r"
typedef struct { uint32_t id; } packet_t;
struct Ring { struct Slot slots[4]; };
enum Kind { A, B };
extern int counter;
typedef void (*cb_t)(int);
void register_cb(cb_t cb);
void on_event(void (*cb)(int), int);
__attribute__((noreturn)) void die(void);
int after_the_junk(packet_t p);
enum Status take_status(enum Status s);
",
        );
        assert_eq!(
            names(&m),
            [
                "register_cb",
                "on_event",
                "die",
                "after_the_junk",
                "take_status"
            ]
        );
        // A typedef'd pointer stays an opaque scalar under its typedef name.
        assert_eq!(m.ffi[0].params[0].ty, ForeignType::Scalar("cb_t".into()));
        // An inline (non-typedef'd) function-pointer parameter is now
        // representable too, opaquely.
        assert!(matches!(m.ffi[1].params[0].ty, ForeignType::Pointer(_)));
        assert_eq!(
            m.ffi[3].params[0].ty,
            ForeignType::Scalar("packet_t".into())
        );
        // An enum lowers to its (default) underlying integer type.
        assert_eq!(m.ffi[4].ret, ForeignType::Scalar("int".into()));
    }
}
