//! The C reader, through libclang: the exported functions of an imported
//! `.h`/`.c`.
//!
//! Embeds libclang (the `clang`/`clang-sys` crates, `runtime` feature) and
//! walks its real AST, the same architecture Zig's `@cImport`, D's
//! `ImportC`, and Swift's `ClangImporter` use — translate with a real C
//! front end, then apply fic's own rules over the result. libclang is
//! loaded at a [`Libclang`] reader's first read and kept for the rest: a
//! project importing no `.h`/`.c` never needs it installed, and a missing
//! libclang at that point is a clean [`Diagnostic`], not a panic.
//!
//! Every top-level, non-`static`, non-`inline` function declared **in the
//! imported file itself** (not pulled in from a successfully-resolved
//! `#include`) is exported — the same rule bindgen applies, because such
//! functions have no linkable symbol. The first declaration of a name wins,
//! so a prototype and its definition in one `.c` count once.
//!
//! The search path is the file's own directory and `<project>/include`. An
//! unresolved `#include` is not a failure: Clang recovers, forward-declaring
//! any tag type referenced afterwards, so a signature that avoids an
//! unresolved typedef still reads correctly.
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

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use clang::{Clang, Entity, EntityKind, Index, StorageClass, Type, TypeKind, Unsaved};

use anyhow::Result;

use crate::foreign::{
    Annotation, ForeignContract, ForeignFn, ForeignKind, ForeignModule, ForeignParam, ForeignType,
    Reader,
};

/// libclang permits one live `Clang` per **process**, and `Clang` is
/// `!Send`: this lock serialises the time each [`Libclang`] holds one.
/// Only `cargo test`'s parallel harness contends. Not re-entrant: while a
/// reader holds libclang, its thread reads through no other.
static CLANG_SLOT: Mutex<()> = Mutex::new(());

/// The first libclang load failure, if any — see [`Loaded::new`].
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

pub(crate) struct C;

/// The C reader: libclang, loaded at the first read and released when the
/// reader is dropped.
#[derive(Default)]
pub(crate) struct Libclang {
    loaded: OnceCell<Result<Loaded, String>>,
}

/// A live `Clang` and the process's slot for it, released after it.
struct Loaded {
    clang: Clang,
    _slot: MutexGuard<'static, ()>,
}

impl Loaded {
    /// Claim the slot and load libclang.
    ///
    /// `Clang::new()` claims its own process-wide slot *before* loading
    /// libclang and never releases it when the load fails, so every later
    /// call would report "an instance of `Clang` already exists" instead of
    /// the real reason: the first failure is kept and reported instead, for
    /// a long-lived process like fic-lsp.
    fn new() -> Result<Self, String> {
        let slot = CLANG_SLOT.lock().unwrap_or_else(PoisonError::into_inner);
        let clang = Clang::new().map_err(|err| LOAD_FAILURE.get_or_init(|| err).clone())?;
        Ok(Self { clang, _slot: slot })
    }
}

impl Reader for Libclang {
    fn read(
        &self,
        src: &str,
        file: &Path,
        path: PathBuf,
        includes: &[PathBuf],
    ) -> Result<ForeignModule, String> {
        let loaded = self.loaded.get_or_init(Loaded::new);
        let clang = &loaded.as_ref().map_err(Clone::clone)?.clang;
        read(clang, src, file, path, includes)
    }
}

/// Read the exported functions of a C file.
///
/// `file` is where the source actually is on disk — what libclang is told,
/// so a quoted `#include "sibling.h"` resolves against the file's own
/// directory whatever the process's working directory is. `path` is the
/// module's identity (its normalised project-relative path, see
/// [`ForeignModules`](crate::foreign::ForeignModules)); the two coincide in
/// tests, never in the driver. `includes` join libclang's and Frama-C's
/// include path.
///
/// # Errors
///
/// If libclang cannot parse the file, a message suitable for a
/// [`Diagnostic`](crate::error::Diagnostic) at the `import` site.
fn read(
    clang: &Clang,
    src: &str,
    file: &Path,
    path: PathBuf,
    includes: &[PathBuf],
) -> Result<ForeignModule, String> {
    let index = Index::new(clang, false, false);
    let unsaved = [Unsaved::new(file, src)];
    // Attach every comment to its declaration: a function's ACSL is kept.
    let mut args = vec![
        "-x".to_string(),
        "c".to_string(),
        "-fparse-all-comments".to_string(),
    ];
    if let Some(dir) = resource_dir() {
        args.push(format!("-resource-dir={dir}"));
    }
    args.extend(includes.iter().map(|dir| format!("-I{}", dir.display())));
    let tu = index
        .parser(file)
        .arguments(&args)
        .unsaved(&unsaved)
        .parse()
        .map_err(|err| format!("libclang could not parse \"{}\": {err}", path.display()))?;

    let mut ffi: Vec<ForeignFn> = Vec::new();
    let mut contracts = BTreeMap::new();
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

        let annotations = acsl(&entity);
        if !annotations.is_empty() {
            contracts.insert(
                name.clone(),
                ForeignContract {
                    contracts: annotations,
                    impurity: None,
                },
            );
        }
        let span = declarator_span(src, &entity);
        ffi.push(ForeignFn {
            name,
            params,
            ret,
            variadic: entity.is_variadic(),
            span,
        });
    }

    let kind = match ForeignKind::of(&path) {
        Some(ForeignKind::CHeader) => ForeignKind::CHeader,
        _ => ForeignKind::CSource,
    };
    Ok(ForeignModule {
        path,
        file: file.to_path_buf(),
        includes: includes.to_vec(),
        kind,
        exports: ffi,
        contracts,
    })
}

/// A libclang [`Type`] reduced to a [`ForeignType`], as spelled. `None`
/// means this reader has no representation for it (an anonymous struct/
/// enum with no tag, an unexposed dependent type); the caller skips the
/// whole function rather than guess.
///
/// A typedef'd name (`uint8_t`, a function-pointer typedef) stays an opaque
/// `Scalar` under its own spelling — a surface signature —
/// while `struct`/`union`/`enum` uses and raw pointers/arrays are
/// classified structurally.
fn foreign_type(ty: &Type<'_>) -> Option<ForeignType> {
    // Classify by the type's *declaration* first, not its `TypeKind` — the
    // kind libclang reports for a plain typedef reference (`uint16_t`,
    // `cb_t`) is not stable across LLVM releases: LLVM 22 reports
    // `Typedef`, LLVM 21 reports `Elaborated` for the identical AST.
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
        // hand (C11 §6.7.6.3p7).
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
/// includes them (`"const char"`, `"volatile uint8_t"`).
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

/// The ACSL blocks in the comment attached to `entity`, delimiters stripped.
/// libclang merges adjacent comments, so a plain one above may share it.
fn acsl(entity: &Entity<'_>) -> Vec<Annotation> {
    let (Some(comment), Some(range)) = (entity.get_comment(), entity.get_comment_range()) else {
        return Vec::new();
    };
    let base = range.get_start().get_file_location().offset as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < comment.len() {
        let rest = &comment[i..];
        let (end, body) = if rest.starts_with("/*") {
            let end = rest.find("*/").map_or(rest.len(), |e| e + 2);
            let body = rest[..end]
                .strip_prefix("/*@")
                .map(|b| b.strip_suffix("*/").unwrap_or(b));
            (end, body)
        } else if rest.starts_with("//") {
            let end = rest.find('\n').unwrap_or(rest.len());
            (end, rest[..end].strip_prefix("//@"))
        } else {
            (rest.chars().next().map_or(1, char::len_utf8), None)
        };
        if let Some(body) = body {
            out.push(Annotation {
                text: body.trim().to_owned(),
                span: base + i..base + i + end,
            });
        }
        i += end;
    }
    out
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
        Libclang::default()
            .read(src, &path, path.clone(), &[])
            .expect("libclang must be installed to run these tests — see LIBCLANG_PATH")
    }

    fn names(m: &ForeignModule) -> Vec<&str> {
        m.exports.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn acsl_comments_are_kept_with_their_function() {
        let m = read(
            "/*@ requires 0 <= r;\n    ensures \\result == r + 1; */\nint tally(int r);\n\
             /* an ordinary comment */\nint other(int x);\n\
             //@ ensures \\result == 0;\nint poll(void);\n\
             /* Pure. */\n/*@ assigns \\nothing; */\nint keep(int r);\n",
        );
        let text = |f: &str| m.contracts.get(f).map(|c| c.contracts[0].text.as_str());
        assert_eq!(
            text("tally"),
            Some("requires 0 <= r;\n    ensures \\result == r + 1;")
        );
        assert_eq!(text("poll"), Some("ensures \\result == 0;"));
        assert_eq!(text("other"), None, "an ordinary comment is not ACSL");
        assert_eq!(text("keep"), Some("assigns \\nothing;"));
    }

    #[test]
    fn prototypes_from_a_demo_style_header() {
        let m = read(
            r#"
#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdbool.h>
#include <stdint.h>
#include "gen/types.h"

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
        let push = &m.exports[2];
        assert_eq!(push.ret, ForeignType::Void);
        assert_eq!(push.params.len(), 2);
        assert_eq!(
            push.params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );
        assert_eq!(push.params[0].name.as_deref(), Some("payload"));
        assert_eq!(push.params[1].ty, ForeignType::Scalar("uint16_t".into()));

        // `struct Slot` resolves even though its defining header
        // (`gen/types.h`) is unresolved: Clang forward-declares the
        // tag when it's first referenced.
        let forward = &m.exports[3];
        assert_eq!(forward.params[0].ty, ForeignType::Struct("Slot".into()));

        let payload = &m.exports[4];
        assert_eq!(
            payload.ret,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );

        let two = &m.exports[6];
        assert_eq!(two.params[0].name, None);
        assert_eq!(two.params[0].ty, ForeignType::Scalar("int".into()));

        let up = &m.exports[7];
        // libclang normalises the user's `unsigned` to its full spelling.
        assert_eq!(up.params[1].ty, ForeignType::Scalar("unsigned int".into()));
        assert_eq!(up.ret, ForeignType::Scalar("int".into()));
    }

    #[test]
    fn spans_cover_the_declarator_only() {
        let src = "int a(void);\n\nvoid b(int x) {\n  return;\n}\n";
        let m = read(src);
        assert_eq!(&src[m.exports[0].span.clone()], "int a(void)");
        assert_eq!(&src[m.exports[1].span.clone()], "void b(int x)");

        // A declaration that *starts* with a macro: the span must use the
        // expansion location (in `src`), not the spelling location (in
        // `<stdbool.h>`).
        let src = "#include <stdbool.h>\nbool ready(void);\n";
        let m = read(src);
        assert_eq!(&src[m.exports[0].span.clone()], "bool ready(void)");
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
        let m = Libclang::default()
            .read(src, &c.join("a.h"), PathBuf::from("c/a.h"), &[])
            .unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            m.path,
            PathBuf::from("c/a.h"),
            "identity is the normalised path"
        );
        assert_eq!(
            m.exports[0].params[0].ty,
            ForeignType::Scalar("my_t".into())
        );
        assert_eq!(m.exports[0].ret, ForeignType::Scalar("my_t".into()));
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
        assert!(m.exports[1].params.is_empty());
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
        assert!(m.exports[0].variadic);
        assert_eq!(
            m.exports[0].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("char".into())))
        );
        assert_eq!(
            m.exports[2].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("uint8_t".into())))
        );
        assert_eq!(
            m.exports[2].params[1].ty,
            ForeignType::Scalar("unsigned long long".into())
        );
        assert_eq!(
            m.exports[3].ret,
            ForeignType::Pointer(Box::new(ForeignType::Pointer(Box::new(
                ForeignType::Scalar("char".into())
            ))))
        );
    }

    /// Typedefs, struct and enum declarations, a global, function pointers
    /// and attributes around the functions: only the functions are read.
    #[test]
    fn only_functions_are_read_among_other_declarations() {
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
        assert_eq!(
            m.exports[0].params[0].ty,
            ForeignType::Scalar("cb_t".into())
        );
        // An inline (non-typedef'd) function-pointer parameter is now
        // representable too, opaquely.
        assert!(matches!(m.exports[1].params[0].ty, ForeignType::Pointer(_)));
        assert_eq!(
            m.exports[3].params[0].ty,
            ForeignType::Scalar("packet_t".into())
        );
        // An enum lowers to its (default) underlying integer type.
        assert_eq!(m.exports[4].ret, ForeignType::Scalar("int".into()));
    }
}
