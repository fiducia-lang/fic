//! A ring worked by a Pancake file, `via region<T, N> by "ring.pnk"`: what
//! fic writes for it, and what fic holds the file to.
//!
//! The file gives the code and fic the specification. fic writes two files
//! to `include/gen/`, both rendered from its table of the steps
//! (`ccfg/steps.rs`, by `model.rs`): [`model`], the steps a ring end may
//! make, each load and store of a ring word a Viper method that requires
//! the step before it; and [`header`], a `requires` and an `ensures` for
//! each of the four [`FUNCTIONS`], as macros over that model.
//! `pancake2viper` then proves that each function makes exactly one run
//! through the steps and returns what that run gives (`fire verify`). What
//! two ends making those steps do to each other is not Viper's to say: the
//! model fic generates for the program makes the same steps, from the same
//! table, and `verifyta` checks the program's queries on it
//! (`xta_backend/steps.rs`).
//!
//! A proof is worth what its statement is, so the file may not touch the
//! statement. [`check`] reads it as a small part of Pancake and rejects
//! everything else:
//!
//! - the four functions, each exported once with word parameters, and
//!   nothing beside them but comments and `#include "gen/ring.pnk"`: no
//!   other directive (a `#define` could rewrite a contract), no other
//!   function, no global;
//! - each function's body opens with fic's two contracts, written as fic
//!   writes them over the function's own parameters; any other annotation
//!   is an `assert`, which Viper proves. So no `assume`, `inhale` or
//!   `trusted`, which are believed, no `use`, which leaves an access's
//!   width unchecked, and no second `requires`, which the generated C
//!   would have to meet and does not know of;
//! - a body is `var`, assignment, `if`, `return` and the four shared
//!   accesses (`!ld32`, `!st32`, `!ldw`, `!stw`): no loop and no call, so
//!   every function returns (Viper proves what holds if it does), and no
//!   foreign call or local store, which the steps do not cover.
//!
//! The reading is fic's own, of the text. `cake` and `pancake2viper` read
//! the file again, and a text the three read differently is not excluded;
//! the rules leave out what could make them differ: an annotation's
//! delimiters in a comment, a comment's in an annotation, digraphs and
//! line continuations.
//!
//! The header also says where the system's rings are mapped ([`window`]):
//! `pancake2viper` matches an access to a ring word by its address, and
//! reads the addresses before the preprocessor runs.

use std::ops::Range;

use crate::foreign::MARKER;

use super::model::{contracts, viper};

/// [`model`]'s file under `include/gen/`.
pub const MODEL_FILE: &str = "ring.vpr";

/// [`header`]'s file under `include/gen/`.
pub const HEADER_FILE: &str = "ring.pnk";

/// The one directive of a ring file.
pub const INCLUDE: &str = "#include \"gen/ring.pnk\"";

/// A ring's page: its words are matched by their offsets in it.
pub const PAGE: u64 = 0x1000;

/// The widest [`window`] fic writes: `pancake2viper` lists every address
/// of it.
pub const WIDEST: u64 = 64 << 20;

/// One function a ring file exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    /// Its name, the symbol the generated C calls.
    pub name: &'static str,
    /// Its contracts: `FIC_RING_<macros>_PRE` and `_POST`.
    pub macros: &'static str,
    /// How many words it takes: the ring's address, its capacity, and for
    /// a send the value.
    pub arity: usize,
}

/// `c!v`: 0 lost, 1 put, 2 put and a request claimed.
pub const SEND: Function = Function {
    name: "fic_ring_send",
    macros: "SEND",
    arity: 3,
};

/// `c.ready` where nothing waits on it: whether a value is there.
pub const READY: Function = Function {
    name: "fic_ring_ready",
    macros: "READY",
    arity: 2,
};

/// A look that leaves a request on an empty ring: 1 with a value seen.
pub const ASK: Function = Function {
    name: "fic_ring_ask",
    macros: "ASK",
    arity: 2,
};

/// The head's value, after a look that saw one.
pub const TAKE: Function = Function {
    name: "fic_ring_take",
    macros: "TAKE",
    arity: 2,
};

/// The four functions of a ring file.
pub const FUNCTIONS: [Function; 4] = [SEND, READY, ASK, TAKE];

/// A message and where in the ring file it is reported.
pub type Fault = (String, Range<usize>);

/// The addresses `lo..hi` that hold the rings mapped at `vaddrs`: from the
/// lowest to a page past the highest.
///
/// # Errors
///
/// A ring off a page boundary, or rings more than [`WIDEST`] apart.
pub fn window(vaddrs: &[u64]) -> Result<Range<u64>, String> {
    let lo = vaddrs.iter().copied().min().unwrap_or(0);
    let hi = vaddrs.iter().copied().max().unwrap_or(0) + PAGE;
    if let Some(off) = vaddrs.iter().find(|v| *v % PAGE != 0) {
        return Err(format!("a ring is mapped at {off:#x}, not at a page"));
    }
    if hi - lo > WIDEST {
        return Err(format!(
            "the rings worked by a Pancake file are mapped from {lo:#x} to {hi:#x}: pancake2viper lists every address between, and fic writes at most {WIDEST:#x} of them"
        ));
    }
    Ok(lo..hi)
}

/// `include/gen/ring.pnk` for the ring file written `by`, its rings mapped
/// in `window`: the contracts under fic's marker, the file's name and the
/// window's ends filled in. `fire verify` renders it the same way and
/// holds the project's copy to the result.
#[must_use]
pub fn header(by: &str, window: &Range<u64>) -> String {
    let spec = contracts()
        .replace("@BY@", by)
        .replace("@LO@", &format!("{:#x}", window.start))
        .replace("@HI@", &format!("{:#x}", window.end));
    format!("{MARKER} for the rings a Pancake file works. Do not edit. */\n{spec}")
}

/// `include/gen/ring.vpr`: the steps as a Viper model, under fic's marker.
#[must_use]
pub fn model() -> String {
    format!(
        "{MARKER}: the steps of a ring a Pancake file works. Do not edit. */\n{}",
        viper()
    )
}

/// Hold the ring file `src` to the rules of this module.
///
/// # Errors
///
/// Every rule it breaks, each where it does.
pub fn check(src: &str) -> Result<(), Vec<Fault>> {
    let mut faults = Vec::new();
    text(src, &mut faults);
    let tokens = lex(src, &mut faults);
    let annotations = tokens
        .iter()
        .filter(|t| matches!(t.kind, Kind::Annotation(_)))
        .count();
    if src.matches("/@").count() != annotations || src.matches("@/").count() != annotations {
        faults.push((
            "an annotation's delimiters inside a comment or an annotation: cake and pancake2viper read them there too".to_owned(),
            0..0,
        ));
    }
    let mut seen = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        match function(src, &tokens, at, &mut faults) {
            Some((name, next)) => {
                if seen.contains(&name) {
                    faults.push((
                        format!("`{name}` is defined twice"),
                        tokens[at].span.clone(),
                    ));
                }
                seen.push(name);
                at = next;
            }
            None => break,
        }
    }
    for f in FUNCTIONS {
        if !seen.contains(&f.name) {
            faults.push((
                format!(
                    "no `export fun 1 {}`: a ring file exports {}",
                    f.name,
                    names()
                ),
                0..0,
            ));
        }
    }
    if faults.is_empty() {
        Ok(())
    } else {
        Err(faults)
    }
}

/// The four names, for a message.
fn names() -> String {
    FUNCTIONS
        .iter()
        .map(|f| format!("`{}`", f.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rules on the text as the preprocessor sees it: the one directive,
/// and no other spelling of one.
fn text(src: &str, faults: &mut Vec<Fault>) {
    let mut start = 0;
    for line in src.split_inclusive('\n') {
        let span = start..start + line.trim_end().len();
        start += line.len();
        let code = line.trim();
        if code.starts_with('#') && code.split_whitespace().collect::<Vec<_>>().join(" ") != INCLUDE
        {
            faults.push((
                format!("a ring file's one directive is `{INCLUDE}`: any other could rewrite the contracts"),
                span.clone(),
            ));
        }
        if code.ends_with('\\') {
            faults.push(("a line continuation in a ring file".to_owned(), span));
        }
    }
    for spelling in ["%:", "??"] {
        if let Some(i) = src.find(spelling) {
            faults.push((
                format!("`{spelling}` in a ring file: the preprocessor may read a directive there"),
                i..i + spelling.len(),
            ));
        }
    }
}

/// What a token is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    /// A name, a keyword or a number.
    Word,
    /// One character of punctuation.
    Punct,
    /// A `/@ … @/` block, and where its text is.
    Annotation(Range<usize>),
}

/// A token of the ring file, outside comments and directives.
#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    span: Range<usize>,
}

impl Token {
    fn text<'s>(&self, src: &'s str) -> &'s str {
        &src[self.span.clone()]
    }

    fn is(&self, src: &str, text: &str) -> bool {
        self.annotation(src).is_none() && self.text(src) == text
    }

    /// An annotation's text, between its delimiters.
    fn annotation<'s>(&self, src: &'s str) -> Option<&'s str> {
        match &self.kind {
            Kind::Annotation(inner) => Some(&src[inner.clone()]),
            Kind::Word | Kind::Punct => None,
        }
    }
}

/// The tokens of `src`. Comments and directive lines are skipped; an
/// annotation is one token.
fn lex(src: &str, faults: &mut Vec<Fault>) -> Vec<Token> {
    let bytes = src.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < bytes.len() {
        let rest = &src[i..];
        let b = bytes[i];
        if b == b'\n' {
            line_start = true;
            i += 1;
        } else if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b'#' && line_start {
            // `text` held it to the include.
            i += rest.find('\n').unwrap_or(rest.len());
        } else if let Some(comment) = rest.strip_prefix("/*") {
            let end = comment.find("*/").map_or(rest.len(), |n| n + 4);
            if rest[..end].contains('\n') {
                line_start = true;
            }
            i += end;
        } else if rest.starts_with("//") {
            i += rest.find('\n').unwrap_or(rest.len());
        } else if let Some(annotation) = rest.strip_prefix("/@") {
            // Unclosed, it runs to the end of the file, and cake rejects it.
            let (inner, end) = annotation
                .find("@/")
                .map_or((annotation.len(), rest.len()), |n| (n, n + 4));
            let span = i..i + end;
            let inner = i + 2..i + 2 + inner;
            if src[inner.clone()].contains("/*") || src[inner.clone()].contains("//") {
                faults.push(("a comment inside an annotation".to_owned(), span.clone()));
            }
            tokens.push(Token {
                kind: Kind::Annotation(inner),
                span,
            });
            line_start = false;
            i += end;
        } else if b.is_ascii_alphanumeric() || b == b'_' {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            tokens.push(Token {
                kind: Kind::Word,
                span: i..i + end,
            });
            line_start = false;
            i += end;
        } else {
            let end = rest.chars().next().map_or(1, char::len_utf8);
            tokens.push(Token {
                kind: Kind::Punct,
                span: i..i + end,
            });
            line_start = false;
            i += end;
        }
    }
    tokens
}

/// The function at `tokens[at]`: `export fun 1 <name>(1 <p>, …) { … }`,
/// one of the four, its body held to the rules. Returns its name and the
/// token after it; `None`, with a fault, where the file stops being read.
fn function(
    src: &str,
    tokens: &[Token],
    at: usize,
    faults: &mut Vec<Fault>,
) -> Option<(&'static str, usize)> {
    let word = |i: usize, text: &str| tokens.get(i).is_some_and(|t| t.is(src, text));
    let stray = |faults: &mut Vec<Fault>| {
        faults.push((
            format!(
                "a ring file holds {}, each `export fun 1 name(1 q, 1 cap…) {{ … }}`, and nothing else",
                names()
            ),
            tokens[at].span.clone(),
        ));
        None
    };
    if !(word(at, "export") && word(at + 1, "fun") && word(at + 2, "1")) {
        return stray(faults);
    }
    let name = tokens.get(at + 3).map(|t| t.text(src));
    let Some(f) = FUNCTIONS.iter().find(|f| Some(f.name) == name) else {
        return stray(faults);
    };
    if !word(at + 4, "(") {
        return stray(faults);
    }
    let mut params = Vec::new();
    let mut i = at + 5;
    while !word(i, ")") {
        if !params.is_empty() {
            if !word(i, ",") {
                return stray(faults);
            }
            i += 1;
        }
        let name = tokens.get(i + 1).filter(|t| t.kind == Kind::Word);
        let (true, Some(name)) = (word(i, "1"), name) else {
            return stray(faults);
        };
        params.push(name.text(src));
        i += 2;
    }
    if params.len() != f.arity {
        faults.push((
            format!("`{}` takes {} words, not {}", f.name, f.arity, params.len()),
            tokens[at + 3].span.clone(),
        ));
    }
    if !word(i + 1, "{") {
        return stray(faults);
    }
    let open = i + 1;
    let mut depth = 0usize;
    let mut close = open;
    loop {
        let Some(t) = tokens.get(close) else {
            faults.push((
                format!("`{}` has no closing `}}`", f.name),
                tokens[open].span.clone(),
            ));
            return None;
        };
        if t.is(src, "{") {
            depth += 1;
        } else if t.is(src, "}") {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        close += 1;
    }
    body(src, f, &params, &tokens[open + 1..close], faults);
    Some((f.name, close + 1))
}

/// The words of a body that are no part of a ring function.
const BARRED: [(&str, &str); 4] = [
    ("while", "a loop: every ring function returns"),
    (
        "raise",
        "an exception: every ring function returns its result",
    ),
    ("tick", "a clock tick"),
    ("break", "a loop: every ring function returns"),
];

/// The accesses of a ring function, after `!`: the widths the ring's words
/// are named with.
const SHARED: [&str; 4] = ["ld32", "st32", "ldw", "stw"];

/// Local memory accesses: a ring function has no memory of its own.
const LOCAL: [&str; 10] = [
    "st", "st8", "st16", "st32", "stw", "lds", "ld8", "ld16", "ld32", "ldw",
];

/// Words a `(` may follow without a call.
const BEFORE_PAREN: [&str; 2] = ["if", "return"];

/// Hold `f`'s body to the rules: fic's two contracts first, then
/// straight-line code over the ring's words.
fn body(src: &str, f: &Function, params: &[&str], tokens: &[Token], faults: &mut Vec<Fault>) {
    let args = params.join(", ");
    for (i, (keyword, suffix)) in [("requires", "PRE"), ("ensures", "POST")]
        .into_iter()
        .enumerate()
    {
        let contract = format!("{keyword} FIC_RING_{}_{suffix}({args})", f.macros);
        let written = tokens.get(i).and_then(|t| t.annotation(src));
        if written.map(words) != Some(words(&contract)) {
            let span = tokens.get(i).map_or(0..0, |t| t.span.clone());
            faults.push((
                format!(
                    "`{}` opens with fic's two contracts and no other: `/@ {contract} @/` is owed here",
                    f.name
                ),
                span,
            ));
        }
    }
    for (i, t) in tokens.iter().enumerate().skip(2) {
        let text = t.text(src);
        let after_bang = i > 0 && tokens[i - 1].is(src, "!");
        let fault = match &t.kind {
            Kind::Annotation(inner) => {
                let inner = &src[inner.clone()];
                let kind = words(inner).first().copied().unwrap_or_default().to_owned();
                (kind != "assert").then(|| {
                    format!(
                        "`{kind}` in `{}`: beside fic's two contracts a ring function may only `assert`, which is proved",
                        f.name
                    )
                })
            }
            Kind::Punct if text == "@" => {
                Some("a foreign call or `@base`: a ring function works the ring's words and nothing else".to_owned())
            }
            Kind::Punct => None,
            Kind::Word if after_bang => (!SHARED.contains(&text)).then(|| {
                format!(
                    "`!{text}`: the ring's words are read and written as `!ld32`, `!st32`, `!ldw` and `!stw`"
                )
            }),
            Kind::Word => {
                let call = tokens.get(i + 1).is_some_and(|n| n.is(src, "("))
                    && !BEFORE_PAREN.contains(&text)
                    && !text.starts_with(|c: char| c.is_ascii_digit());
                if let Some((_, why)) = BARRED.iter().find(|(w, _)| *w == text) {
                    Some(format!("`{text}` in `{}`: {why}", f.name))
                } else if LOCAL.contains(&text) {
                    Some(format!(
                        "`{text}` in `{}`: a ring function has no memory of its own; a ring word is `!{text}`",
                        f.name
                    ))
                } else if call {
                    Some(format!(
                        "a call to `{text}` in `{}`: a ring function calls nothing",
                        f.name
                    ))
                } else {
                    None
                }
            }
        };
        if let Some(message) = fault {
            faults.push((message, t.span.clone()));
        }
    }
}

/// `text` as words and single punctuation characters, without its spaces.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let c = rest.chars().next().expect("in bounds");
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let end = if c.is_ascii_alphanumeric() || c == '_' {
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        out.push(&rest[..end]);
        i += end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ccfg::steps::OPS;

    /// The demo's ring file: the one the rules are written for.
    const RING: &str = include_str!("../../../demo/copier-pancake/ring.pnk");

    fn faults(src: &str) -> String {
        check(src)
            .expect_err("rejected")
            .into_iter()
            .map(|(m, _)| m)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `RING` with the first `from` replaced by `to`.
    fn with(from: &str, to: &str) -> String {
        assert!(RING.contains(from), "{from}");
        RING.replacen(from, to, 1)
    }

    #[test]
    fn the_demo_s_ring_file_keeps_the_rules() {
        assert_eq!(check(RING), Ok(()));
    }

    #[test]
    fn a_contract_is_fic_s_as_written() {
        // Weakened, strengthened, or over other arguments.
        for (from, to) in [
            (
                "/@ ensures FIC_RING_SEND_POST(q, cap, v) @/",
                "/@ ensures true @/",
            ),
            (
                "/@ requires FIC_RING_TAKE_PRE(q, cap) @/",
                "/@ requires FIC_RING_TAKE_PRE(q, cap) && false @/",
            ),
            (
                "/@ requires FIC_RING_ASK_PRE(q, cap) @/",
                "/@ requires FIC_RING_ASK_PRE(cap, q) @/",
            ),
            (
                "/@ ensures FIC_RING_READY_POST(q, cap) @/",
                "/@ ensures FIC_RING_ASK_POST(q, cap) @/",
            ),
        ] {
            let e = faults(&with(from, to));
            assert!(
                e.contains("opens with fic's two contracts and no other"),
                "{to}: {e}"
            );
        }
        // Spacing is not the contract.
        let spaced = with(
            "/@ requires FIC_RING_SEND_PRE(q, cap, v) @/",
            "/@requires  FIC_RING_SEND_PRE( q,cap , v )@/",
        );
        assert_eq!(check(&spaced), Ok(()));
        // The contracts are over the function's own parameters.
        let renamed = RING
            .replace("fic_ring_ready(1 q, 1 cap)", "fic_ring_ready(1 ring, 1 n)")
            .replace("FIC_RING_READY_PRE(q, cap)", "FIC_RING_READY_PRE(ring, n)")
            .replace(
                "FIC_RING_READY_POST(q, cap)",
                "FIC_RING_READY_POST(ring, n)",
            );
        assert_eq!(check(&renamed), Ok(()));
    }

    #[test]
    fn nothing_is_believed_and_nothing_is_owed_beside_the_contracts() {
        for (kind, annotation) in [
            ("assume", "/@ assume false @/"),
            ("inhale", "/@ inhale false @/"),
            ("trusted", "/@ trusted @/"),
            ("use", "/@ use FIC_TAIL @/"),
            ("requires", "/@ requires cap == 4 @/"),
            ("shared", "/@ shared rw u8 FIC_TAIL[0..8] @/"),
        ] {
            let src = with("var tail = 0;", &format!("{annotation}\n    var tail = 0;"));
            let e = faults(&src);
            assert!(
                e.contains(&format!("`{kind}` in `fic_ring_send`: beside fic's two contracts a ring function may only `assert`")),
                "{e}"
            );
        }
        let asserted = with("var tail = 0;", "/@ assert cap >= 1 @/\n    var tail = 0;");
        assert_eq!(check(&asserted), Ok(()));
    }

    #[test]
    fn the_one_directive_is_the_include() {
        for directive in [
            "#define FIC_RING_SEND_PRE(q, cap, v) true",
            "#undef FIC_RING_SEND_POST",
            "#include \"mine.pnk\"",
            "  # define FIC_AT_TAIL 4",
        ] {
            let e = faults(&format!("{directive}\n{RING}"));
            assert!(
                e.contains("a ring file's one directive is `#include \"gen/ring.pnk\"`"),
                "{e}"
            );
        }
        let e = faults(&format!("%:define FIC_AT_TAIL 4\n{RING}"));
        assert!(e.contains("`%:` in a ring file"), "{e}");
        let e = faults(&with("var tail = 0;", "var tail = 0; \\\n"));
        assert!(e.contains("a line continuation"), "{e}");
    }

    #[test]
    fn a_ring_file_holds_the_four_functions_and_nothing_else() {
        let helper = format!("{RING}\nfun 1 helper(1 x) {{ return x; }}\n");
        assert!(faults(&helper).contains("and nothing else"));
        let global = format!("global 1 count;\n{RING}");
        assert!(faults(&global).contains("and nothing else"));
        let stray = format!("/@ predicate p() @/\n{RING}");
        assert!(faults(&stray).contains("and nothing else"));
        let extra = format!("{RING}\nexport fun 1 fic_ring_peek(1 q) {{ return 0; }}\n");
        assert!(faults(&extra).contains("and nothing else"));
        let missing = &RING[..RING
            .find("/* The receiver, with a value seen")
            .expect("take's comment")];
        let e = faults(missing);
        assert!(e.contains("no `export fun 1 fic_ring_take`"), "{e}");
        let e = faults(&with("fic_ring_ready(1 q, 1 cap)", "fic_ring_ready(1 q)"));
        assert!(e.contains("`fic_ring_ready` takes 2 words, not 1"), "{e}");
        let twice = format!(
            "{RING}\n{}",
            &RING[RING.find("export fun 1 fic_ring_ready").unwrap()
                ..RING
                    .find("/* The receiver: is a value there, and if not")
                    .unwrap()]
        );
        assert!(faults(&twice).contains("`fic_ring_ready` is defined twice"));
    }

    #[test]
    fn a_ring_function_is_straight_line_code_over_the_ring_s_words() {
        for (from, to, why) in [
            (
                "return tail != head;",
                "while tail != head { } return 1;",
                "`while` in `fic_ring_ready`: a loop",
            ),
            (
                "return tail != head;",
                "return other(tail);",
                "a call to `other` in `fic_ring_ready`",
            ),
            (
                "return tail != head;",
                "@notify(0, 0, 0, 0); return 1;",
                "a foreign call or `@base`",
            ),
            (
                "return tail != head;",
                "st8 q, 1; return 1;",
                "`st8` in `fic_ring_ready`: a ring function has no memory of its own",
            ),
            (
                "!ld32 tail, q + FIC_AT_TAIL;\n    return",
                "!ld8 tail, q + FIC_AT_TAIL;\n    return",
                "`!ld8`: the ring's words are read and written as",
            ),
        ] {
            let e = faults(&with(from, to));
            assert!(e.contains(why), "{to}: {e}");
        }
    }

    #[test]
    fn a_file_that_ends_early_is_rejected_not_read_past() {
        for cut in [
            "/@",
            "/@ requires",
            "/*",
            "export fun 1 fic_ring_send(1 q",
            "{",
        ] {
            let at = RING.find("export fun 1 fic_ring_take").expect("take");
            assert!(check(&format!("{}{cut}", &RING[..at])).is_err(), "{cut}");
        }
        assert!(check("").is_err());
    }

    #[test]
    fn an_annotation_s_delimiters_stay_out_of_comments() {
        let e = faults(&format!("/* /@ assume false @/ */\n{RING}"));
        assert!(
            e.contains("an annotation's delimiters inside a comment"),
            "{e}"
        );
        let e = faults(&with(
            "/@ requires FIC_RING_ASK_PRE(q, cap) @/",
            "/@ requires FIC_RING_ASK_PRE(q, cap) /* @/",
        ));
        assert!(e.contains("a comment inside an annotation"), "{e}");
    }

    #[test]
    fn the_header_names_each_ring_word_in_the_window() {
        let window = window(&[0x4000_1000, 0x4000_0000, 0x4000_3000]).expect("pages");
        assert_eq!(window, 0x4000_0000..0x4000_4000);
        let header = header("ring.pnk", &window);
        assert!(header.starts_with(MARKER), "{header}");
        for line in [
            "/* The rings worked by \"ring.pnk\". */",
            "#define FIC_RINGS_LO 0x40000000",
            "#define FIC_RINGS_HI 0x40004000",
            "/@ shared rw u32 FIC_TAIL[0x40000000 + 0..0x40004000:4096] @/",
            "/@ shared rw u32 FIC_HEAD[0x40000000 + 4..0x40004000:4096] @/",
            "/@ shared rw u32 FIC_FLAG[0x40000000 + 8..0x40004000:4096] @/",
            "/@ shared rw u64 FIC_SLOT[0x40000000 + 16..0x40004000:8] @/",
        ] {
            assert!(header.contains(line), "{line}: {header}");
        }
        for placeholder in ["@BY@", "@LO@", "@HI@"] {
            assert!(!header.contains(placeholder), "{header}");
        }
        assert!(
            header.ends_with("#endif /* FIC_GEN_RING_PNK */\n"),
            "{header}"
        );
        assert!(model().ends_with(&viper()));
        assert!(super::window(&[0x4000_0800]).is_err());
        assert!(super::window(&[0x4000_0000, 0x4000_0000 + WIDEST]).is_err());
    }

    /// The four functions are the table's four calls, each with its two
    /// contracts.
    #[test]
    fn every_function_is_a_call_of_the_table_with_its_contracts() {
        let spec = contracts();
        for (f, op) in FUNCTIONS.iter().zip(OPS) {
            assert_eq!(f.name, format!("fic_ring_{}", op.name));
            assert_eq!(f.macros, op.name.to_uppercase());
            for suffix in ["PRE", "POST"] {
                let name = format!("#define FIC_RING_{}_{suffix}(", f.macros);
                assert!(spec.contains(&name), "{name}");
            }
        }
    }
}
