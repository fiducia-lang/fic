//! The Pancake reader: the `export fun`s of an imported `.pnk`, with the
//! verifier annotations and the side-effect facts the contracts need.
//!
//! A scanner over the source text, not a Pancake parser: it recognises
//! function headers, brace-delimited bodies, comments, `/@ … @/` annotation
//! blocks and preprocessor lines, and reads nothing else. No toolchain is
//! involved — `cake` compiles the file and `pancake2viper` proves it; fic
//! only needs to know what is exported and what it promises.
//!
//! `[inline] [export] fun [<shape>] <name>(<shape> <p>, …) { … }` (modifier
//! order and shape grammar match Pancake's own PEG,
//! `panPEGScript.sml`/`panPtreeConversionScript.sml` in `CakeML/cakeml`'s
//! `pancake/parser/`; this reader does not enforce the order, only `fun`'s
//! position). A function is exported to fic when every shape is the literal
//! `1`, a machine word — the only shape an export may cross the boundary
//! with. A function with a tuple shape (`{…}`), or a named shape (a
//! reference to a `struct` declaration — Pancake's `Named` shape,
//! `panLangScript.sml`), is skipped: the reader never resolves a `struct`
//! declaration, so it never guesses what such a shape's width is. `main` is
//! never exported (`cake` itself rejects an exported `main`,
//! `panStaticScript.sml`). An omitted return shape is a word.
//!
//! Per function: the *leading* run of `/@ … @/` blocks in the body (the
//! position `pancake2viper` reads `requires`/`ensures` from), the functions
//! it calls, and why it is impure, if it is — an FFI call `@f(…)`, a store
//! (`st`, `st8`, `st32`, `!st…`), a shared-memory load (`!ld…`), `raise`,
//! or an assignment to a `global` — made transitive through callees. Loop
//! invariants and in-body assertions are the verifier's; not read.
//!
//! Why a scanner and not `cake`'s own frontend: checked directly against a
//! captured `cake --pancake --explore` listing (`pan_fun_to_display_def`,
//! `pancake/pan_passesScript.sml`) — that dump is real parsed shapes/params/
//! body/annotation text, but it structurally never carries `export`/`inline`
//! (dropped unconditionally by the printer, at every one of its tapped
//! stages) and it runs after `cpp`, so a `.fis` constant used in a contract
//! is already a bare literal by the time cake sees it. Neither gap is a
//! flag away from being fixed. If Pancake ever grows a libclang-equivalent —
//! a stable, versioned tool for reading a file's exported signatures
//! (name, shape, export-ness) straight from the pre-`cpp` source, the way
//! the C reader defers to libclang instead of hand-parsing — this scanner
//! should retire in its favour, the same way #364 retired `cake --explore`.

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use crate::foreign::{
    Annotation, ForeignFn, ForeignLang, ForeignModule, ForeignParam, ForeignType,
};

/// Read the exported functions of a Pancake file. Never fails: what the
/// scanner cannot classify is left out, as the C reader leaves out a
/// function whose type it cannot classify.
pub(crate) fn read(src: &str, path: PathBuf) -> ForeignModule {
    let mut funs = scan(src);
    propagate_impurity(&mut funs);

    let mut fns: Vec<ForeignFn> = Vec::new();
    for f in funs {
        if !f.exported || f.name == "main" || !f.ret_word {
            continue;
        }
        let Some(params) = f.params else {
            continue; // a shape that is not a word, or one this reader cannot read
        };
        if fns.iter().any(|g| g.name == f.name) {
            continue; // first declaration of a name wins
        }
        fns.push(ForeignFn {
            name: f.name.to_owned(),
            params: params
                .into_iter()
                .map(|p| ForeignParam {
                    name: Some(p.to_owned()),
                    ty: ForeignType::Word,
                })
                .collect(),
            ret: ForeignType::Word,
            variadic: false,
            span: f.span,
            annotations: f.annotations,
            impurity: f.impurity,
        });
    }

    ForeignModule {
        path,
        lang: ForeignLang::Pancake,
        fns,
        complete: true,
    }
}

/// One `fun` of the file, exported or not — every function takes part in
/// the purity analysis.
struct Fun<'s> {
    name: &'s str,
    exported: bool,
    /// Parameter names; `None` when some shape is not the word `1`.
    params: Option<Vec<&'s str>>,
    /// The return shape is the word `1` (or omitted).
    ret_word: bool,
    /// `export … fun … )` — the header.
    span: Range<usize>,
    annotations: Vec<Annotation>,
    callees: Vec<String>,
    impurity: Option<String>,
}

/// Statement keywords that look like calls in `name(`.
const KEYWORDS: &[&str] = &[
    "if", "while", "return", "raise", "st", "st8", "st32", "lds", "ld8", "ld32", "ldw", "stw",
];

/// Every `fun` of the file with its body facts, plus the `global`s so that
/// an assignment to one counts as an effect.
fn scan(src: &str) -> Vec<Fun<'_>> {
    let mut c = Cursor::new(src);
    let mut funs = Vec::new();
    let mut globals: Vec<&str> = Vec::new();
    let mut pending_export = false;
    let mut export_start = 0;

    loop {
        c.skip_trivia(true);
        let Some(b) = c.peek() else { break };
        if !is_ident_start(b) {
            c.i += 1;
            pending_export = false;
            continue;
        }
        let start = c.i;
        let word = c.ident();
        match word {
            "export" => {
                pending_export = true;
                export_start = start;
            }
            "inline" => {}
            "global" => {
                // `global <shape> <name> …`
                c.skip_trivia(true);
                let _shape = c.shape();
                c.skip_trivia(true);
                if let Some(b) = c.peek() {
                    if is_ident_start(b) {
                        globals.push(c.ident());
                    }
                }
                pending_export = false;
            }
            "fun" => {
                let header_start = if pending_export { export_start } else { start };
                if let Some(f) = c.function(header_start, pending_export, &globals) {
                    funs.push(f);
                }
                pending_export = false;
            }
            _ => pending_export = false,
        }
    }
    funs
}

/// A function that calls an impure, or an unknown, function is impure.
fn propagate_impurity(funs: &mut [Fun<'_>]) {
    loop {
        let known: HashMap<String, Option<String>> = funs
            .iter()
            .map(|f| (f.name.to_owned(), f.impurity.clone()))
            .collect();
        let mut changed = false;
        for f in funs.iter_mut() {
            if f.impurity.is_some() {
                continue;
            }
            for callee in &f.callees {
                let reason = match known.get(callee) {
                    Some(Some(why)) => format!("calls `{callee}`, which {why}"),
                    Some(None) => continue,
                    None => format!("calls `{callee}`, which is not defined in the file"),
                };
                f.impurity = Some(reason);
                changed = true;
                break;
            }
        }
        if !changed {
            return;
        }
    }
}

struct Cursor<'s> {
    src: &'s str,
    i: usize,
}

impl<'s> Cursor<'s> {
    fn new(src: &'s str) -> Self {
        Self { src, i: 0 }
    }

    fn bytes(&self) -> &'s [u8] {
        self.src.as_bytes()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes().get(self.i).copied()
    }

    fn at(&self, s: &str) -> bool {
        self.bytes()[self.i..].starts_with(s.as_bytes())
    }

    /// Skip whitespace and comments; with `directives`, preprocessor lines
    /// (and their `\` continuations) and annotation blocks as well — the
    /// top-level view, where an annotation belongs to no function.
    fn skip_trivia(&mut self, directives: bool) {
        loop {
            match self.peek() {
                Some(b) if b.is_ascii_whitespace() => self.i += 1,
                Some(b'/') if self.at("/*") => {
                    self.i = self.src[self.i + 2..]
                        .find("*/")
                        .map_or(self.src.len(), |n| self.i + 2 + n + 2);
                }
                Some(b'/') if self.at("//") => self.skip_line(),
                Some(b'/') if directives && self.at("/@") => {
                    self.annotation();
                }
                Some(b'#') if directives && self.at_line_start() => {
                    // A directive runs to the end of the line, continued by `\`.
                    loop {
                        self.skip_line();
                        let continued = self.i > 0
                            && self.bytes()[..self.i]
                                .iter()
                                .rev()
                                .find(|b| !b.is_ascii_whitespace() || **b == b'\n')
                                .is_some_and(|b| *b == b'\\');
                        if !continued || self.peek().is_none() {
                            break;
                        }
                        self.i += 1;
                    }
                }
                _ => return,
            }
        }
    }

    fn at_line_start(&self) -> bool {
        self.bytes()[..self.i]
            .iter()
            .rev()
            .take_while(|b| **b != b'\n')
            .all(u8::is_ascii_whitespace)
    }

    fn skip_line(&mut self) {
        self.i = self.src[self.i..]
            .find('\n')
            .map_or(self.src.len(), |n| self.i + n);
    }

    /// The identifier at the cursor (caller checked `is_ident_start`).
    fn ident(&mut self) -> &'s str {
        let start = self.i;
        while self.peek().is_some_and(is_ident) {
            self.i += 1;
        }
        &self.src[start..self.i]
    }

    /// A shape at the cursor: digits, a balanced `{…}`/`<…>`, or an
    /// identifier — a named `struct` reference (Pancake's `Named` shape)
    /// this reader does not resolve. Returns whether it is the word `1`;
    /// `None` when there is no shape here.
    fn shape(&mut self) -> Option<bool> {
        match self.peek()? {
            b if b.is_ascii_digit() => {
                let start = self.i;
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.i += 1;
                }
                Some(&self.src[start..self.i] == "1")
            }
            b'{' => {
                self.balanced(b'{', b'}');
                Some(false)
            }
            b'<' => {
                self.balanced(b'<', b'>');
                Some(false)
            }
            _ => None,
        }
    }

    /// Skip a balanced group starting at the cursor; comments and
    /// annotations inside it are skipped as text.
    fn balanced(&mut self, open: u8, close: u8) {
        let mut depth = 0usize;
        while let Some(b) = self.peek() {
            if self.at("/*") || self.at("//") || self.at("/@") {
                self.skip_trivia(true);
                continue;
            }
            self.i += 1;
            if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
                if depth == 0 {
                    return;
                }
            }
        }
    }

    /// The `/@ … @/` block at the cursor.
    fn annotation(&mut self) -> Option<Annotation> {
        if !self.at("/@") {
            return None;
        }
        let start = self.i;
        let end = self.src[start + 2..]
            .find("@/")
            .map_or(self.src.len(), |n| start + 2 + n + 2);
        self.i = end;
        let inner = &self.src[start + 2..end.saturating_sub(2).max(start + 2)];
        Some(Annotation {
            text: inner.trim().to_owned(),
            span: start..end,
        })
    }

    /// After `fun`: the header, then the body's facts.
    fn function(
        &mut self,
        header_start: usize,
        exported: bool,
        globals: &[&'s str],
    ) -> Option<Fun<'s>> {
        self.skip_trivia(true);
        // `[<shape>] <name>`: a shape, or an identifier that is the name if
        // `(` follows it and a shape otherwise.
        let mut ret_word = true;
        let name = if let Some(word) = self.shape() {
            ret_word = word;
            self.skip_trivia(true);
            if !self.peek().is_some_and(is_ident_start) {
                return None;
            }
            self.ident()
        } else {
            if !self.peek().is_some_and(is_ident_start) {
                return None;
            }
            let first = self.ident();
            self.skip_trivia(true);
            if self.peek() == Some(b'(') {
                first
            } else {
                // `first` was a shape spelled by name — unreadable here.
                ret_word = false;
                if !self.peek().is_some_and(is_ident_start) {
                    return None;
                }
                self.ident()
            }
        };
        self.skip_trivia(true);
        if self.peek() != Some(b'(') {
            return None;
        }
        self.i += 1;
        let params = self.params();
        // `params` consumed the closing `)`.
        let span = header_start..self.i;
        self.skip_trivia(true);
        if self.peek() != Some(b'{') {
            return None;
        }
        let open = self.i;
        self.balanced(b'{', b'}');
        let close = self.i.saturating_sub(1);
        let body = Body::new(self.src, open + 1, close);
        let (annotations, rest) = body.leading_annotations();
        let (callees, impurity) = rest.effects(globals);
        Some(Fun {
            name,
            exported,
            params,
            ret_word,
            span,
            annotations,
            callees,
            impurity,
        })
    }

    /// `<shape> <name>, …)` — the names when every shape is a word.
    fn params(&mut self) -> Option<Vec<&'s str>> {
        let mut names = Vec::new();
        let mut all_words = true;
        loop {
            self.skip_trivia(true);
            match self.peek()? {
                b')' => {
                    self.i += 1;
                    return all_words.then_some(names);
                }
                b',' => self.i += 1,
                _ => {
                    // A shape then a name; a lone identifier is a name with
                    // no readable shape.
                    let word = if let Some(w) = self.shape() {
                        Some(w)
                    } else {
                        if !self.peek().is_some_and(is_ident_start) {
                            return None;
                        }
                        let first = self.ident();
                        self.skip_trivia(true);
                        if self.peek().is_some_and(is_ident_start) {
                            None // `first` was a shape spelled by name
                        } else {
                            names.push(first);
                            all_words = false;
                            continue;
                        }
                    };
                    self.skip_trivia(true);
                    if !self.peek().is_some_and(is_ident_start) {
                        return None;
                    }
                    names.push(self.ident());
                    if word != Some(true) {
                        all_words = false;
                    }
                }
            }
        }
    }
}

/// A function body, `src[start..end]`.
struct Body<'s> {
    src: &'s str,
    start: usize,
    end: usize,
}

impl<'s> Body<'s> {
    fn new(src: &'s str, start: usize, end: usize) -> Self {
        Self { src, start, end }
    }

    /// The leading run of annotation blocks, and the body after them.
    fn leading_annotations(&self) -> (Vec<Annotation>, Body<'s>) {
        let mut c = Cursor {
            src: &self.src[..self.end],
            i: self.start,
        };
        let mut out = Vec::new();
        loop {
            c.skip_trivia(false);
            match c.annotation() {
                Some(a) => out.push(a),
                None => break,
            }
        }
        (out, Body::new(self.src, c.i, self.end))
    }

    /// The functions this body calls, and why it is impure if it is.
    fn effects(&self, globals: &[&str]) -> (Vec<String>, Option<String>) {
        let mut c = Cursor {
            src: &self.src[..self.end],
            i: self.start,
        };
        let mut callees: Vec<String> = Vec::new();
        let mut impurity: Option<String> = None;
        let mut note = |why: String| {
            if impurity.is_none() {
                impurity = Some(why);
            }
        };
        while c.i < c.src.len() {
            c.skip_trivia(true);
            let Some(b) = c.peek() else { break };
            match b {
                b'@' => {
                    c.i += 1;
                    if c.peek().is_some_and(is_ident_start) {
                        let name = c.ident();
                        c.skip_trivia(false);
                        if c.peek() == Some(b'(') {
                            note(format!("calls the foreign function `@{name}`"));
                        }
                    }
                }
                b'!' => {
                    c.i += 1;
                    if c.peek().is_some_and(is_ident_start) {
                        let word = c.ident();
                        if word.starts_with("st") {
                            note("writes shared memory".to_owned());
                        } else if word.starts_with("ld") {
                            note("reads shared memory".to_owned());
                        }
                    }
                }
                b if is_ident_start(b) => {
                    let word = c.ident();
                    match word {
                        "st" | "st8" | "st32" | "stw" => note("stores to memory".to_owned()),
                        "raise" => note("raises an exception".to_owned()),
                        _ => {
                            c.skip_trivia(false);
                            if c.peek() == Some(b'(') && !KEYWORDS.contains(&word) {
                                if !callees.iter().any(|k| k == word) {
                                    callees.push(word.to_owned());
                                }
                            } else if globals.contains(&word)
                                && c.peek() == Some(b'=')
                                && !c.at("==")
                            {
                                note(format!("writes the global variable `{word}`"));
                            }
                        }
                    }
                }
                _ => c.i += 1,
            }
        }
        (callees, impurity)
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = r#"/* Ping-pong device code in Pancake, with Viper contracts. */
#include "pingpongpan_types.pnk"

/@ method ffidbg(c: Int, cl: Int, a: Int, al: Int) @/
#define MSG_PING 1
#define MSG_PONG 2

export fun 1 say_ping() {
    @dbg(0, 0, 0, MSG_PING);
    return 0;
}

export fun 1 say_pong() {
    @dbg(0, 0, 0, MSG_PONG);
    return 0;
}

/* Count one bounce. */
export fun 1 tally(1 r) {
    /@ requires 0 <= r && r < ROUNDS @/
    /@ ensures retval == r + 1 @/
    return r + 1;
}

export fun 1 keep_playing(1 r) {
    /@ requires 0 <= r @/
    /@ ensures retval == (r < ROUNDS ? 1 : 0) @/
    return r < ROUNDS;
}
"#;

    fn module(src: &str) -> ForeignModule {
        read(src, PathBuf::from("pingpong.pnk"))
    }

    fn names(m: &ForeignModule) -> Vec<&str> {
        m.fns.iter().map(|f| f.name.as_str()).collect()
    }

    #[test]
    fn the_demo_exports_four_word_functions() {
        let m = module(DEMO);
        assert!(m.complete);
        assert_eq!(m.lang, ForeignLang::Pancake);
        assert_eq!(names(&m), ["say_ping", "say_pong", "tally", "keep_playing"]);
        let tally = &m.fns[2];
        assert_eq!(tally.params.len(), 1);
        assert_eq!(tally.params[0].name.as_deref(), Some("r"));
        assert_eq!(tally.params[0].ty, ForeignType::Word);
        assert_eq!(tally.ret, ForeignType::Word);
        assert!(!tally.variadic);
        assert_eq!(&DEMO[tally.span.clone()], "export fun 1 tally(1 r)");
        assert!(m.fns[0].params.is_empty());
    }

    #[test]
    fn leading_annotations_are_kept_verbatim() {
        let m = module(DEMO);
        let texts = |i: usize| -> Vec<&str> {
            m.fns[i]
                .annotations
                .iter()
                .map(|a| a.text.as_str())
                .collect()
        };
        assert_eq!(
            texts(2),
            ["requires 0 <= r && r < ROUNDS", "ensures retval == r + 1"]
        );
        assert_eq!(
            texts(3),
            ["requires 0 <= r", "ensures retval == (r < ROUNDS ? 1 : 0)"]
        );
        assert!(
            texts(0).is_empty(),
            "the file-level `method` block is not a function's"
        );
        let span = &m.fns[2].annotations[0].span;
        assert_eq!(&DEMO[span.clone()], "/@ requires 0 <= r && r < ROUNDS @/");
    }

    #[test]
    fn ffi_calls_make_a_function_impure_and_arithmetic_does_not() {
        let m = module(DEMO);
        assert_eq!(
            m.fns[0].impurity.as_deref(),
            Some("calls the foreign function `@dbg`")
        );
        assert!(m.fns[2].impurity.is_none());
        assert!(m.fns[3].impurity.is_none());
    }

    #[test]
    fn only_exports_with_word_shapes_and_not_main() {
        let m = module(
            "fun 1 hidden(1 r) { return r; }\n\
             export fun 1 main() { return 0; }\n\
             export fun {1,1} pair(1 r) { return <r, r>; }\n\
             export fun 1 tuple_arg({1,1} p) { return 0; }\n\
             export fun 1 macro_shape(word p) { return p; }\n\
             export fun no_shape(1 p) { return p; }\n\
             export inline fun 1 quick(1 a, 1 b) { return a + b; }\n\
             export fun 1 quick(1 a) { return a; }\n",
        );
        assert_eq!(names(&m), ["no_shape", "quick"]);
        assert_eq!(m.fns[1].params.len(), 2, "first declaration of a name wins");
    }

    #[test]
    fn comments_directives_and_annotations_are_skipped() {
        let m = module(
            "// export fun 1 not_here() { }\n\
             /* export fun 1 nor_here() { } */\n\
             #define export_fun 1 // a macro named like the keyword\n\
             #define TWO(a, b) \\\n    export fun 1 nope() { }\n\
             /@ extern function f(x: Int): Bool @/\n\
             export fun 1 real() { /* { */ return 1; /* } */ }\n",
        );
        assert_eq!(names(&m), ["real"]);
        assert!(m.fns[0].annotations.is_empty());
    }

    #[test]
    fn impurity_reaches_through_callees_and_unknown_callees() {
        let m = module(
            "fun 1 poke() { st 0, 1; return 0; }\n\
             fun 1 shared() { !st8 0, 1; return 0; }\n\
             export fun 1 via_store(1 r) { poke(); return r; }\n\
             export fun 1 via_shared(1 r) { return shared() + r; }\n\
             export fun 1 via_unknown(1 r) { return mystery(r); }\n\
             export fun 1 pure_call(1 r) { return twice(r); }\n\
             fun 1 twice(1 r) { return r * 2; }\n\
             export fun 1 raises() { raise Err 1; return 0; }\n\
             global 1 counter = 0;\n\
             export fun 1 bumps() { counter = counter + 1; return counter; }\n\
             export fun 1 compares() { return counter == 1; }\n",
        );
        let by: std::collections::HashMap<&str, Option<&str>> = m
            .fns
            .iter()
            .map(|f| (f.name.as_str(), f.impurity.as_deref()))
            .collect();
        assert_eq!(
            by["via_store"],
            Some("calls `poke`, which stores to memory")
        );
        assert_eq!(
            by["via_shared"],
            Some("calls `shared`, which writes shared memory")
        );
        assert_eq!(
            by["via_unknown"],
            Some("calls `mystery`, which is not defined in the file")
        );
        assert_eq!(by["pure_call"], None);
        assert_eq!(by["raises"], Some("raises an exception"));
        assert_eq!(by["bumps"], Some("writes the global variable `counter`"));
        assert_eq!(by["compares"], None);
    }
}
