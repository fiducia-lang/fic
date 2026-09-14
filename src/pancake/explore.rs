//! Decode the explorer's initial-program listing into Pancake functions with
//! their leading contract annotations.
//!
//! The shapes fic relies on (from `pan_passesScript.sml`'s
//! `pan_fun_to_display` / `pan_prog_to_display`):
//!
//! ```text
//! (<shape> func <name> ((<param> : <shape>) …) <body>)
//! (<shape> global <name> := <exp>)
//! (seq <stmt> …)                        n-ary, nested freely
//! (annot "location" "(l:c l:c)")        interleaved everywhere
//! (annot "@" " requires … ")            a /@ … @/ annotation
//! (ext_call <ffi> <e> <e> <e> <e>)      @ffi(…)
//! (shared_mem_load …) / (shared_mem_store …)
//! (mem <addr> := [32bit|byte] <e>)      st / st32 / st8
//! (global <name> := <e>)                assignment to a global
//! (call <f> (<args>) <handler>) / (tail_call <f> (<args>))
//! (<v> := (call …)) / (dec (<shape> <v> := (call …)) <body>)
//! ```
//!
//! Contracts are the *leading* run of `"@"` annotations in a body — the same
//! position pancake2viper requires for `requires`/`ensures`. Loop
//! invariants and in-body assertions are pancake2viper's concern and are not
//! read here.

use std::collections::{HashMap, HashSet};

use anyhow::{bail, Result};

use super::sexpr::{cut_initial_program, parse_all, Sexpr};

/// One Pancake function as decoded from the explorer listing.
#[derive(Debug, Clone)]
pub struct PancakeFn {
    /// Function name (the C symbol when exported).
    pub name: String,
    /// Parameter names in declaration order.
    pub params: Vec<String>,
    /// `requires` clause texts without the keyword, in source order.
    pub requires: Vec<String>,
    /// `ensures` clause texts without the keyword, in source order.
    pub ensures: Vec<String>,
    /// Why the function is impure (`None` when pure): no FFI call, memory or
    /// shared-memory store, global write, or `raise`, directly or through the
    /// Pancake functions it calls.
    pub impurity: Option<String>,
    /// Pancake functions called directly from the body.
    pub callees: Vec<String>,
}

impl PancakeFn {
    /// `true` when calling the function has no side effect — required of
    /// functions used in guards, which the C if-chain may evaluate more than
    /// once and which UPPAAL requires to be side-effect free.
    pub fn is_pure(&self) -> bool {
        self.impurity.is_none()
    }
}

/// A decoded Pancake program: the PD's concatenated `.pnk` imports.
#[derive(Debug, Clone, Default)]
pub struct PancakeProgram {
    /// Functions in listing order.
    pub functions: Vec<PancakeFn>,
    /// Global variable names.
    pub globals: Vec<String>,
}

impl PancakeProgram {
    /// Look a function up by name.
    pub fn function(&self, name: &str) -> Option<&PancakeFn> {
        self.functions.iter().find(|f| f.name == name)
    }
}

/// Decode `cake --pancake --explore` stdout into a [`PancakeProgram`].
pub fn decode(explore_stdout: &str) -> Result<PancakeProgram> {
    let section = cut_initial_program(explore_stdout)?;
    let forms = parse_all(section)?;

    let mut program = PancakeProgram::default();
    for form in &forms {
        let Some(items) = form.as_list() else {
            bail!("unexpected bare token `{form:?}` at the top level of the explorer listing");
        };
        if let Some(i) = position_of(items, "func") {
            program.functions.push(decode_function(items, i)?);
        } else if let Some(i) = position_of(items, "global") {
            match items.get(i + 1).and_then(Sexpr::as_atom) {
                Some(name) => program.globals.push(name.to_string()),
                None => bail!("malformed global declaration in explorer listing: {form:?}"),
            }
        } else {
            bail!("unrecognised top-level form in explorer listing: {form:?}");
        }
    }
    propagate_impurity(&mut program.functions);
    Ok(program)
}

/// Index of the first atom equal to `word` in `items`.
fn position_of(items: &[Sexpr], word: &str) -> Option<usize> {
    items.iter().position(|s| s.as_atom() == Some(word))
}

fn decode_function(items: &[Sexpr], func_at: usize) -> Result<PancakeFn> {
    let name = items
        .get(func_at + 1)
        .and_then(Sexpr::as_atom)
        .map(str::to_string);
    let params = items.get(func_at + 2).and_then(Sexpr::as_list);
    let body = items.get(func_at + 3);
    let (Some(name), Some(params), Some(body)) = (name, params, body) else {
        bail!("malformed function form in explorer listing: {items:?}");
    };

    let mut param_names = Vec::new();
    for p in params {
        match p.as_list().and_then(|l| l.first()).and_then(Sexpr::as_atom) {
            Some(n) => param_names.push(n.to_string()),
            None => bail!("malformed parameter `{p:?}` of Pancake function `{name}`"),
        }
    }

    let (requires, ensures) = leading_contracts(body);
    let mut scan = Scan::default();
    scan.visit(body);

    Ok(PancakeFn {
        name,
        params: param_names,
        requires,
        ensures,
        impurity: scan.impurity,
        callees: scan.callees,
    })
}

/// Flatten nested `seq` forms into a statement list.
fn flatten<'a>(stmt: &'a Sexpr, out: &mut Vec<&'a Sexpr>) {
    match stmt.as_list() {
        Some(items) if stmt.is_form("seq") => {
            for s in &items[1..] {
                flatten(s, out);
            }
        }
        _ => out.push(stmt),
    }
}

/// `(annot <kind> <text>)` → `(kind, text)`.
fn annotation(stmt: &Sexpr) -> Option<(&str, &str)> {
    if !stmt.is_form("annot") {
        return None;
    }
    let items = stmt.as_list()?;
    Some((items.get(1)?.as_str()?, items.get(2)?.as_str()?))
}

/// The leading `requires`/`ensures` annotations of a function body.
fn leading_contracts(body: &Sexpr) -> (Vec<String>, Vec<String>) {
    let mut stmts = Vec::new();
    flatten(body, &mut stmts);

    let mut requires = Vec::new();
    let mut ensures = Vec::new();
    for stmt in stmts {
        match annotation(stmt) {
            Some(("location", _)) => {}
            Some(("@", text)) => {
                let text = text.trim();
                if let Some(rest) = clause(text, "requires") {
                    requires.push(rest);
                } else if let Some(rest) = clause(text, "ensures") {
                    ensures.push(rest);
                } else {
                    // Any other annotation keyword (assert, inhale, …) is
                    // body-level: the contract block has ended.
                    break;
                }
            }
            _ => break,
        }
    }
    (requires, ensures)
}

/// `"<keyword> <rest>"` → `Some(rest)` when `text` starts with the keyword as
/// a whole word.
fn clause(text: &str, keyword: &str) -> Option<String> {
    let rest = text.strip_prefix(keyword)?;
    if rest.starts_with(char::is_whitespace) {
        Some(rest.trim().to_string())
    } else {
        None
    }
}

/// Side-effect scan over a function body.
#[derive(Default)]
struct Scan {
    impurity: Option<String>,
    callees: Vec<String>,
}

impl Scan {
    fn note(&mut self, reason: String) {
        if self.impurity.is_none() {
            self.impurity = Some(reason);
        }
    }

    fn visit(&mut self, node: &Sexpr) {
        let Some(items) = node.as_list() else {
            return;
        };
        let head = items.first().and_then(Sexpr::as_atom);
        let second = items.get(1).and_then(Sexpr::as_atom);
        let third = items.get(2).and_then(Sexpr::as_atom);
        match head {
            Some("ext_call") => self.note(format!(
                "calls the foreign function `@{}`",
                second.unwrap_or("?")
            )),
            Some("shared_mem_load") => self.note("reads shared memory".to_string()),
            Some("shared_mem_store") => self.note("writes shared memory".to_string()),
            Some("mem") if third == Some(":=") => self.note("stores to memory".to_string()),
            Some("global") if third == Some(":=") => self.note(format!(
                "writes the global variable `{}`",
                second.unwrap_or("?")
            )),
            Some("raise") => self.note("raises an exception".to_string()),
            Some("call" | "tail_call") => {
                if let Some(callee) = second {
                    if !self.callees.iter().any(|c| c == callee) {
                        self.callees.push(callee.to_string());
                    }
                }
            }
            _ => {}
        }
        for child in items {
            self.visit(child);
        }
    }
}

/// Make impurity transitive through calls: a function that calls an impure
/// (or unknown) function is impure. Iterates to a fixed point.
fn propagate_impurity(functions: &mut [PancakeFn]) {
    loop {
        let impurity: HashMap<String, Option<String>> = functions
            .iter()
            .map(|f| (f.name.clone(), f.impurity.clone()))
            .collect();
        let mut changed = false;
        for f in functions.iter_mut() {
            if f.impurity.is_some() {
                continue;
            }
            for callee in &f.callees {
                let reason = match impurity.get(callee) {
                    Some(Some(why)) => Some(format!("calls `{callee}`, which {why}")),
                    Some(None) => None,
                    None => Some(format!(
                        "calls `{callee}`, which is not defined in the program"
                    )),
                };
                if let Some(reason) = reason {
                    f.impurity = Some(reason);
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            return;
        }
    }
}

/// Names declared `export fun` in preprocessed Pancake source.
///
/// The explorer does not print a function's `export` flag, so this is read
/// from the text: `export [inline] fun [<shape>] <name> (`. Comments are
/// already gone (the preprocessor strips them).
pub fn exported_functions(preprocessed: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let bytes = preprocessed.as_bytes();
    let mut search_from = 0;
    while let Some(rel) = preprocessed[search_from..].find("export") {
        let at = search_from + rel;
        search_from = at + "export".len();
        // `export` must be a whole word.
        if at > 0 && is_ident_byte(bytes[at - 1]) {
            continue;
        }
        let mut rest = preprocessed[search_from..].trim_start();
        if let Some(r) = rest.strip_prefix("inline") {
            rest = r.trim_start();
        }
        let Some(r) = rest.strip_prefix("fun") else {
            continue;
        };
        if !r.starts_with(char::is_whitespace) {
            continue;
        }
        let mut r = r.trim_start();
        // Optional return shape: `1`, `{1,2}` or `<1,2>`.
        if r.starts_with(|c: char| c.is_ascii_digit()) {
            r = r
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start();
        } else if r.starts_with(['{', '<']) {
            let mut depth = 0usize;
            let mut end = 0;
            for (i, c) in r.char_indices() {
                match c {
                    '{' | '<' => depth += 1,
                    '}' | '>' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            r = r[end..].trim_start();
        }
        let name: String = r
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() && r[name.len()..].trim_start().starts_with('(') {
            names.insert(name);
        }
    }
    names
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cake --pancake --explore` on the ping-pong prototype (arm8-64, job 2960).
    const LISTING: &str = r#"# initial pancake program

(1 func main ()
   (seq
      (annot "location" "(3:19 3:20)")
      (return (Const 0x0))))

(1 global scratch := (Const 0x0))

(1 func say_ping ()
   (seq
      (seq
         (annot "location" "(5:4 5:15)")
         (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x1)))
      (seq
         (annot "location" "(6:11 6:12)")
         (return (Const 0x0)))))

(1 func tally ((r : 1))
   (seq
      (seq
         (annot "location" "(9:4 9:35)")
         (annot "@" " requires 0 <= r && r < 5 "))
      (seq
         (annot "location" "(10:4 10:34)")
         (annot "@" " ensures retval == r + 1 "))
      (seq
         (annot "location" "(11:11 11:15)")
         (return (Add (Var local r) (Const 0x1))))))

(1 func keep_playing ((r : 1))
   (seq
      (seq
         (annot "location" "(14:4 14:26)")
         (annot "@" " requires 0 <= r "))
      (seq
         (annot "location" "(15:4 15:44)")
         (annot "@" " ensures retval == (r < 5 ? 1 : 0) "))
      (seq
         (annot "location" "(16:11 16:15)")
         (return (Less (Var local r) (Const 0x5))))))

# after pan_simp

(1 func main () (return (Const 0x0)))
"#;

    /// Global write, memory store, declaring call and tail call.
    const IMPURE: &str = r#"# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func f ((r : 1))
   (seq
      (seq
         (annot "location" "(2:2 3:14)")
         (annot "@" " requires 0 <= r &&\n     r < 10 "))
      (seq
         (annot "location" "(4:2 4:32)")
         (annot "@" " ensures retval == r + 1 "))
      (seq
         (annot "location" "(5:9 5:13)")
         (return (Add (Var local r) (Const 0x1))))))

(1 global g := (Const 0x0))

(1 func h ((r : 1))
   (seq
      (seq
         (annot "location" "(9:2 9:6)")
         (global g := (Var local r)))
      (seq
         (annot "location" "(10:5 10:12)")
         (mem (BaseAddr) := (Var local r)))
      (seq
         (annot "location" "(11:6 12:11)")
         (dec (1 k := (call f ((Var local r))))
            (seq
               (annot "location" "(12:2 12:11)")
               (tail_call f ((Var local k))))))))

(1 func via_say ()
   (seq
      (call say_ping () no_handler)
      (return (Const 0x0))))

(1 func say_ping ()
   (seq
      (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x1))
      (return (Const 0x0))))
"#;

    #[test]
    fn decodes_functions_params_and_contracts() {
        let program = decode(LISTING).unwrap();
        assert_eq!(program.globals, vec!["scratch"]);
        let names: Vec<_> = program.functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["main", "say_ping", "tally", "keep_playing"]);

        let tally = program.function("tally").unwrap();
        assert_eq!(tally.params, vec!["r"]);
        assert_eq!(tally.requires, vec!["0 <= r && r < 5"]);
        assert_eq!(tally.ensures, vec!["retval == r + 1"]);
        assert!(tally.is_pure());

        let keep = program.function("keep_playing").unwrap();
        assert_eq!(keep.ensures, vec!["retval == (r < 5 ? 1 : 0)"]);
        assert!(keep.is_pure());

        let main = program.function("main").unwrap();
        assert!(main.params.is_empty());
        assert!(main.requires.is_empty() && main.ensures.is_empty());
    }

    #[test]
    fn ffi_calls_make_a_function_impure() {
        let program = decode(LISTING).unwrap();
        let say = program.function("say_ping").unwrap();
        assert_eq!(
            say.impurity.as_deref(),
            Some("calls the foreign function `@dbg`")
        );
    }

    #[test]
    fn stores_global_writes_and_calls_are_detected() {
        let program = decode(IMPURE).unwrap();
        let f = program.function("f").unwrap();
        assert!(f.is_pure());
        assert_eq!(f.requires, vec!["0 <= r &&\n     r < 10"]);

        let h = program.function("h").unwrap();
        assert_eq!(
            h.impurity.as_deref(),
            Some("writes the global variable `g`")
        );
        assert_eq!(h.callees, vec!["f"]);

        // Impurity is transitive through Pancake calls.
        let via = program.function("via_say").unwrap();
        assert_eq!(
            via.impurity.as_deref(),
            Some("calls `say_ping`, which calls the foreign function `@dbg`")
        );
    }

    #[test]
    fn contract_block_ends_at_first_statement() {
        let listing = r#"# initial pancake program

(1 func f ((r : 1))
   (seq
      (annot "@" " ensures retval == r ")
      (dec (1 k := (Var local r))
         (seq
            (annot "@" " assert k == r ")
            (return (Var local k))))))
"#;
        let program = decode(listing).unwrap();
        let f = program.function("f").unwrap();
        assert_eq!(f.ensures, vec!["retval == r"]);
        assert!(f.requires.is_empty());
    }

    #[test]
    fn export_scan_reads_preprocessed_text() {
        let src = "fun 1 helper(1 x) { return x; }\nexport fun 1 tally(1 r) {\n return r + 1; }\n\
                   export fun keep_playing(1 r) { return r < 5; }\nexport inline fun {1,2} pair() { return <1,2>; }\n\
                   exported_thing fun 1 nope() { return 0; }\n";
        let names = exported_functions(src);
        let mut sorted: Vec<_> = names.into_iter().collect();
        sorted.sort();
        assert_eq!(sorted, vec!["keep_playing", "pair", "tally"]);
    }

    #[test]
    fn rejects_unknown_top_level_forms() {
        assert!(decode("# initial pancake program\n\n(1 mystery x)\n").is_err());
        assert!(decode("no header").is_err());
    }
}
