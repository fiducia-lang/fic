//! Foreign code may not use Microkit: channels, IRQs and output belong in
//! the `.fi`, where the model sees them. A scan of the source, comments,
//! literals and Pancake's `/@ … @/` blocks skipped, finds the first use:
//! in C the header `microkit.h` named (as an `#include` names it, `<…>` or
//! `"…"`) or an identifier `microkit_…`, in Pancake an FFI call
//! `@microkit_…`.

use std::ops::Range;

use super::ForeignLang;

/// The first use of Microkit in `src`: its span and what it names.
#[must_use]
pub fn first_use(src: &str, lang: ForeignLang) -> Option<(Range<usize>, String)> {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => i = skip_to(b, i, b"\n"),
            b'/' if b.get(i + 1) == Some(&b'*') => i = skip_past(b, i + 2, b"*/"),
            b'/' if lang == ForeignLang::Pancake && b.get(i + 1) == Some(&b'@') => {
                i = skip_past(b, i + 2, b"@/");
            }
            q @ (b'"' | b'\'') if lang == ForeignLang::C => {
                let end = skip_literal(b, i);
                let closed = end > i + 1 && b[end - 1] == q;
                let inner = (i + 1)..if closed { end - 1 } else { end };
                let text = &src[inner.clone()];
                if q == b'"' && (text == HEADER || text.ends_with("/microkit.h")) {
                    return Some((inner, text.to_owned()));
                }
                i = end;
            }
            b'@' if lang == ForeignLang::Pancake => {
                let (start, end) = ident(b, i + 1);
                if src[start..end].starts_with("microkit_") {
                    return Some((i..end, format!("@{}", &src[start..end])));
                }
                i = end.max(i + 1);
            }
            c if lang == ForeignLang::C && (c.is_ascii_alphabetic() || c == b'_') => {
                let (start, end) = ident(b, i);
                let name = &src[start..end];
                if name.starts_with("microkit_") {
                    return Some((start..end, name.to_owned()));
                }
                if name == "microkit" && src[end..].starts_with(".h") {
                    return Some((start..end + 2, HEADER.to_owned()));
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    None
}

/// Microkit's header.
const HEADER: &str = "microkit.h";

/// The identifier starting at `i`, as a byte range (empty if none).
fn ident(b: &[u8], i: usize) -> (usize, usize) {
    let end = b
        .iter()
        .skip(i)
        .position(|&c| !(c.is_ascii_alphanumeric() || c == b'_'))
        .map_or(b.len(), |n| i + n);
    (i, end)
}

/// The index of `end` at or after `i`, or the end of `b`.
fn skip_to(b: &[u8], i: usize, end: &[u8]) -> usize {
    b.get(i..)
        .and_then(|rest| rest.windows(end.len()).position(|w| w == end))
        .map_or(b.len(), |n| i + n)
}

/// Just past `end`, searched from `i`, or the end of `b`.
fn skip_past(b: &[u8], i: usize, end: &[u8]) -> usize {
    (skip_to(b, i, end) + end.len()).min(b.len())
}

/// Past the string or character literal opening at `i`.
fn skip_literal(b: &[u8], i: usize) -> usize {
    let quote = b[i];
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            c if c == quote => return j + 1,
            b'\n' => return j,
            _ => j += 1,
        }
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(src: &str, lang: ForeignLang) -> Option<&str> {
        first_use(src, lang).map(|(span, _)| &src[span])
    }

    #[test]
    fn c_finds_an_include_or_a_call_and_nothing_quoted_or_commented() {
        let c = ForeignLang::C;
        assert_eq!(found("#include <microkit.h>\n", c), Some("microkit.h"));
        assert_eq!(
            found("  #  include \"sel4/microkit.h\"\n", c),
            Some("sel4/microkit.h")
        );
        for hidden in [
            "#include /* platform */ <microkit.h>\n",
            "#/**/include <microkit.h>\n",
            "#include \\\n<microkit.h>\n",
            "#error can't build here\n#include <microkit.h>\n",
        ] {
            assert_eq!(found(hidden, c), Some("microkit.h"), "{hidden}");
        }
        assert_eq!(
            found("int f(void) { microkit_dbg_puts(\"x\"); return 0; }", c),
            Some("microkit_dbg_puts")
        );
        assert_eq!(
            found("void g(void) { microkit_notify(3); }", c),
            Some("microkit_notify")
        );
        for clean in [
            "// microkit_dbg_puts\nint f(void);",
            "/* #include <microkit.h> microkit_x */ int f(void);",
            "const char *s = \"microkit_dbg_puts\"; char c = '\"';",
            "#include <stdint.h>\nint my_microkit_x(void); int microkitx;",
            "#error can't\nint microkit;",
        ] {
            assert_eq!(found(clean, c), None, "{clean}");
        }
    }

    #[test]
    fn pancake_finds_a_microkit_ffi_call_outside_comments_and_annotations() {
        let p = ForeignLang::Pancake;
        assert_eq!(
            found("fun f() { @microkit_dbg_putc(0, 0, 0, 65); return 0; }", p),
            Some("@microkit_dbg_putc")
        );
        for clean in [
            "fun f() { @dbg(0, 0, 0, 1); return 0; }",
            "/@ requires @microkit_x @/ fun f() { return 0; }",
            "// @microkit_dbg_putc\nfun f() { return 0; }",
        ] {
            assert_eq!(found(clean, p), None, "{clean}");
        }
    }
}
