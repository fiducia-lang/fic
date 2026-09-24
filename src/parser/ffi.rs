//! Foreign-source readers: the declarations a `.fi` program imports (#349).
//!
//! Everything that turns text into `ast/` lives under `parser/`, including
//! the readers for the files an `import` names. Each reader produces a
//! [`ForeignModule`] of exported functions with *surface* signatures
//! ([`ForeignType`]) — no lowering to fic types, no toolchain, no libclang:
//! pure source. The type system projects the result later; calling
//! convention and symbol location are the backend's.
//!
//! # The C reader
//!
//! Best-effort and never failing: it walks the file's top level and keeps
//! every function declarator it understands, skipping everything else
//! (typedefs, structs, globals, macros, anything it cannot parse) to the
//! next `;` or balanced `}`. Bodies are skipped by brace matching. Exported
//! ⇔ neither `static` nor `inline` — the same rule bindgen applies, because
//! such functions have no linkable symbol. The first declaration of a name
//! wins, so a prototype and its definition in one `.c` count once.
//!
//! Types are kept as spelled: `unsigned int` → `Scalar("unsigned int")`,
//! `uint8_t` → `Scalar("uint8_t")`, `const uint8_t *` →
//! `Pointer(Scalar("uint8_t"))`, `struct Slot` → `Struct("Slot")`, `void`
//! → `Void`; `const`/`volatile`/`restrict` are dropped. Parameter names are
//! optional (`int f(int)`); a trailing `...` sets `variadic`; an array
//! parameter (`uint8_t buf[]`) decays to a pointer.
//!
//! Rust and Pancake readers are later slices of #349; until then their
//! modules are returned `complete == false`.

use std::path::PathBuf;

use winnow::combinator::opt;
use winnow::error::{ContextError, ErrMode};
use winnow::stream::{Location, Stream};
use winnow::token::{literal, take_till};
use winnow::Parser;

use super::lexer::{identifier, ws, Input, PResult};
use crate::ast::{ForeignFn, ForeignLang, ForeignModule, ForeignParam, ForeignType};

/// C type-specifier keywords a scalar spelling is built from.
const BUILTIN: &[&str] = &[
    "void", "char", "short", "int", "long", "unsigned", "signed", "float", "double", "_Bool",
    "bool",
];
/// Qualifiers that do not change the call and are dropped.
const QUALIFIER: &[&str] = &[
    "const",
    "volatile",
    "restrict",
    "__restrict",
    "__restrict__",
];
/// Storage-class / function specifiers recorded before the type.
const SPECIFIER: &[&str] = &[
    "static",
    "inline",
    "__inline",
    "__inline__",
    "extern",
    "register",
];

/// Read the exported functions of an imported file.
///
/// Only C (`.c`/`.h`) is read today; a Rust or Pancake file yields an
/// incomplete module whose alias still resolves but whose functions are
/// unknown.
pub fn parse(src: &str, path: PathBuf, lang: ForeignLang) -> ForeignModule {
    if lang != ForeignLang::C {
        return ForeignModule {
            path,
            lang,
            fns: Vec::new(),
            complete: false,
        };
    }

    let mut input = Input::new(src);
    let mut fns: Vec<ForeignFn> = Vec::new();
    loop {
        skip_trivia(&mut input);
        if input.eof_offset() == 0 {
            break;
        }
        let checkpoint = input.checkpoint();
        match function_decl(&mut input) {
            Ok(Some(func)) => {
                if !fns.iter().any(|f| f.name == func.name) {
                    fns.push(func);
                }
            }
            Ok(None) => {} // static / inline: parsed, not exported
            Err(_) => {
                input.reset(&checkpoint);
                skip_item(&mut input);
            }
        }
    }

    ForeignModule {
        path,
        lang,
        fns,
        complete: true,
    }
}

/// Whitespace, comments, and preprocessor lines (with `\` continuations).
fn skip_trivia(input: &mut Input<'_>) {
    loop {
        let before = input.current_token_start();
        let _ = ws(input);
        if input.peek_token() == Some('#') {
            let _ = input.next_token();
            loop {
                let line: &str = take_till::<_, _, ContextError>(0.., '\n')
                    .parse_next(input)
                    .unwrap_or("");
                if line.trim_end().ends_with('\\') && input.peek_token() == Some('\n') {
                    let _ = input.next_token();
                    continue;
                }
                break;
            }
        }
        if input.current_token_start() == before {
            break;
        }
    }
}

/// Skip one top-level item the declarator parser rejected: through the next
/// `;` at depth 0, or through the `}` that closes a brace group opened at
/// depth 0 (a `struct`/`enum` body, a function with an unparsable
/// signature). Comments and string/char literals are opaque.
fn skip_item(input: &mut Input<'_>) {
    let mut depth = 0usize;
    let mut opened = false;
    while let Some(c) = input.next_token() {
        match c {
            '/' if input.peek_token() == Some('/') => {
                let _ = take_till::<_, _, ContextError>(0.., '\n').parse_next(input);
            }
            '/' if input.peek_token() == Some('*') => skip_block_comment(input),
            '"' | '\'' => skip_literal(input, c),
            '{' => {
                depth += 1;
                opened = true;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && opened {
                    return;
                }
            }
            ';' if depth == 0 => return,
            _ => {}
        }
    }
}

/// Skip a function body whose opening `{` has just been consumed.
fn skip_body(input: &mut Input<'_>) {
    let mut depth = 1usize;
    while let Some(c) = input.next_token() {
        match c {
            '/' if input.peek_token() == Some('/') => {
                let _ = take_till::<_, _, ContextError>(0.., '\n').parse_next(input);
            }
            '/' if input.peek_token() == Some('*') => skip_block_comment(input),
            '"' | '\'' => skip_literal(input, c),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
            _ => {}
        }
    }
}

/// Skip a `/* ... */` comment whose `/` has just been consumed.
fn skip_block_comment(input: &mut Input<'_>) {
    let _ = input.next_token(); // '*'
    let mut prev = '\0';
    while let Some(c) = input.next_token() {
        if prev == '*' && c == '/' {
            return;
        }
        prev = c;
    }
}

/// Skip a string or char literal whose opening quote `q` has just been consumed.
fn skip_literal(input: &mut Input<'_>, q: char) {
    while let Some(c) = input.next_token() {
        match c {
            '\\' => {
                let _ = input.next_token();
            }
            c if c == q => return,
            _ => {}
        }
    }
}

fn fail<T>() -> PResult<T> {
    Err(ErrMode::Backtrack(ContextError::new()))
}

/// One function declarator at top level:
/// `specifiers* TYPE name ( params ) ( ; | { body } )`.
///
/// `Ok(Some)` = exported; `Ok(None)` = parsed but `static`/`inline`;
/// `Err` = not a function declarator (caller skips the item).
fn function_decl(input: &mut Input<'_>) -> PResult<Option<ForeignFn>> {
    let start = input.current_token_start();

    let mut is_static = false;
    let mut is_inline = false;
    loop {
        let checkpoint = input.checkpoint();
        let Ok(word) = identifier.parse_next(input) else {
            break;
        };
        if SPECIFIER.contains(&word) {
            is_static |= word == "static";
            is_inline |= word != "static" && word != "extern" && word != "register";
            let _ = ws(input);
        } else {
            input.reset(&checkpoint);
            break;
        }
    }

    let ret = c_type(input)?;
    let _ = ws(input);
    let name = identifier.parse_next(input)?;
    let _ = ws(input);
    literal("(").parse_next(input)?;
    let (params, variadic) = params(input)?;
    let end = input.current_token_start();
    let _ = ws(input);

    match input.next_token() {
        Some(';') => {}
        Some('{') => skip_body(input),
        _ => return fail(),
    }

    if is_static || is_inline {
        return Ok(None);
    }
    Ok(Some(ForeignFn {
        name: name.to_owned(),
        params,
        ret,
        variadic,
        span: start..end,
    }))
}

/// A parameter list after its `(`, through the closing `)`.
fn params(input: &mut Input<'_>) -> PResult<(Vec<ForeignParam>, bool)> {
    let mut list = Vec::new();
    let _ = ws(input);
    if opt(literal(")")).parse_next(input)?.is_some() {
        return Ok((list, false)); // `f()` — unspecified in C, empty for us
    }
    // `f(void)`
    {
        let checkpoint = input.checkpoint();
        if identifier.parse_next(input).ok() == Some("void") {
            let _ = ws(input);
            if opt(literal(")")).parse_next(input)?.is_some() {
                return Ok((list, false));
            }
        }
        input.reset(&checkpoint);
    }
    loop {
        let _ = ws(input);
        if opt(literal("...")).parse_next(input)?.is_some() {
            let _ = ws(input);
            literal(")").parse_next(input)?;
            return Ok((list, true));
        }
        let mut ty = c_type(input)?;
        let _ = ws(input);
        let name = opt(identifier).parse_next(input)?.map(str::to_owned);
        let _ = ws(input);
        if opt(literal("[")).parse_next(input)?.is_some() {
            take_till(0.., ']').parse_next(input)?;
            literal("]").parse_next(input)?;
            ty = ForeignType::Pointer(Box::new(ty)); // array parameter decays
            let _ = ws(input);
        }
        list.push(ForeignParam { name, ty });
        match input.next_token() {
            Some(',') => {}
            Some(')') => return Ok((list, false)),
            _ => return fail(),
        }
    }
}

/// A type as spelled: qualifiers and specifier words, a `struct`/`union`/
/// `enum` tag or a single typedef name, then pointer stars.
fn c_type(input: &mut Input<'_>) -> PResult<ForeignType> {
    let mut words: Vec<&str> = Vec::new();
    let mut tag: Option<(&str, &str)> = None;
    loop {
        let _ = ws(input);
        let checkpoint = input.checkpoint();
        let Ok(word) = identifier.parse_next(input) else {
            break;
        };
        if QUALIFIER.contains(&word) {
            continue;
        }
        if matches!(word, "struct" | "union" | "enum") {
            if tag.is_some() || !words.is_empty() {
                return fail();
            }
            let _ = ws(input);
            let name = identifier.parse_next(input)?;
            tag = Some((word, name));
            continue;
        }
        if BUILTIN.contains(&word) {
            if tag.is_some() {
                return fail();
            }
            words.push(word);
            continue;
        }
        if words.is_empty() && tag.is_none() {
            // A typedef name is the whole specifier; the next identifier is
            // the declarator.
            words.push(word);
            break;
        }
        // The declarator name (or something else): not part of the type.
        input.reset(&checkpoint);
        break;
    }

    let mut ty = match (tag, words.as_slice()) {
        (Some(("struct", name)), _) => ForeignType::Struct(name.to_owned()),
        (Some((kind, name)), _) => ForeignType::Scalar(format!("{kind} {name}")),
        (None, ["void"]) => ForeignType::Void,
        (None, []) => return fail(),
        (None, words) => ForeignType::Scalar(words.join(" ")),
    };

    loop {
        let _ = ws(input);
        if opt(literal("*")).parse_next(input)?.is_none() {
            break;
        }
        ty = ForeignType::Pointer(Box::new(ty));
        // Qualifiers after a star (`char *const p`) are dropped too.
        loop {
            let _ = ws(input);
            let checkpoint = input.checkpoint();
            match identifier.parse_next(input) {
                Ok(word) if QUALIFIER.contains(&word) => {}
                _ => {
                    input.reset(&checkpoint);
                    break;
                }
            }
        }
    }
    Ok(ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> ForeignModule {
        parse(src, PathBuf::from("c/test.h"), ForeignLang::C)
    }

    fn names(m: &ForeignModule) -> Vec<&str> {
        m.fns.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn prototypes_from_a_demo_style_header() {
        let m = read(
            r#"
#ifndef CHANNEL_H
#define CHANNEL_H

#include <stdbool.h>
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
        let push = &m.fns[2];
        assert_eq!(push.ret, ForeignType::Void);
        assert_eq!(push.params.len(), 2);
        assert_eq!(
            push.params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );
        assert_eq!(push.params[0].name.as_deref(), Some("payload"));
        assert_eq!(push.params[1].ty, ForeignType::Scalar("uint16_t".into()));

        let forward = &m.fns[3];
        assert_eq!(forward.params[0].ty, ForeignType::Struct("Slot".into()));

        let payload = &m.fns[4];
        assert_eq!(
            payload.ret,
            ForeignType::Pointer(Box::new(ForeignType::Void))
        );

        let two = &m.fns[6];
        assert_eq!(two.params[0].name, None);
        assert_eq!(two.params[0].ty, ForeignType::Scalar("int".into()));

        let up = &m.fns[7];
        assert_eq!(up.params[1].ty, ForeignType::Scalar("unsigned".into()));
        assert_eq!(up.ret, ForeignType::Scalar("int".into()));
    }

    #[test]
    fn spans_cover_the_declarator_only() {
        let src = "int a(void);\n\nvoid b(int x) {\n  return;\n}\n";
        let m = read(src);
        assert_eq!(&src[m.fns[0].span.clone()], "int a(void)");
        assert_eq!(&src[m.fns[1].span.clone()], "void b(int x)");
    }

    #[test]
    fn definitions_count_once_and_statics_are_not_exported() {
        let m = read(
            r#"
#include "c/util.h"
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
        assert!(m.fns[1].params.is_empty());
    }

    #[test]
    fn variadic_pointer_qualifiers_and_arrays() {
        let m = read(
            "int eth_log(const char *fmt, ...);\n\
             void set_mac(uint8_t *dst, const uint8_t *src);\n\
             void fill(uint8_t buf[], unsigned long long n);\n\
             char *const *names(void);\n",
        );
        assert_eq!(names(&m), ["eth_log", "set_mac", "fill", "names"]);
        assert!(m.fns[0].variadic);
        assert_eq!(
            m.fns[0].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("char".into())))
        );
        assert_eq!(
            m.fns[2].params[0].ty,
            ForeignType::Pointer(Box::new(ForeignType::Scalar("uint8_t".into())))
        );
        assert_eq!(
            m.fns[2].params[1].ty,
            ForeignType::Scalar("unsigned long long".into())
        );
        assert_eq!(
            m.fns[3].ret,
            ForeignType::Pointer(Box::new(ForeignType::Pointer(Box::new(
                ForeignType::Scalar("char".into())
            ))))
        );
    }

    #[test]
    fn unparsable_items_are_skipped_without_losing_later_prototypes() {
        let m = read(
            r#"
typedef struct { uint32_t id; } packet_t;
struct Ring { struct Slot slots[4]; };
enum Kind { A, B };
extern int counter;
typedef void (*cb_t)(int);
void register_cb(cb_t cb);          /* typedef'd pointer: an opaque scalar */
void on_event(void (*cb)(int), int); /* inline function-pointer declarator: skipped */
__attribute__((noreturn)) void die(void);
int after_the_junk(packet_t p);
"#,
        );
        assert_eq!(names(&m), ["register_cb", "after_the_junk"]);
        assert_eq!(m.fns[0].params[0].ty, ForeignType::Scalar("cb_t".into()));
        assert_eq!(
            m.fns[1].params[0].ty,
            ForeignType::Scalar("packet_t".into())
        );
    }

    #[test]
    fn other_languages_are_incomplete_modules() {
        let m = parse("fn x() {}", PathBuf::from("d.rs"), ForeignLang::Rust);
        assert!(!m.complete);
        assert!(m.fns.is_empty());
        assert_eq!(m.lang, ForeignLang::Rust);
    }
}
