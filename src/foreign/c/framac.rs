//! Frama-C, driven for its ACSL.
//!
//! libclang gives fic a C function's signature but not its contract: Clang
//! has no ACSL, and the annotations sit in comments it discards. Frama-C is
//! C's contract front end, so fic asks it rather than re-implementing one.
//!
//! # Why `-print`
//!
//! `frama-c -print -no-unicode <file>` re-prints the translation unit with
//! each function's contract normalised and attached to it — macros
//! expanded, `\old` inserted where an `ensures` names a parameter, and
//! plain ASCII operators:
//!
//! ```text
//! /*@ requires 0 <= r < 5;
//!     ensures \result == \old(r) + 1;
//!     assigns \nothing; */
//! int tally(int r)
//! ```
//!
//! That is exactly the shape [`super::acsl`] reads, on headers as well as
//! on `.c` files. The Server plugin's JSON API (`-server-stdio`) would
//! avoid re-reading pretty-printed text, but it is marked experimental in
//! Frama-C 32 and needs a request protocol for information this already
//! gives directly; `-print` was the smaller and steadier dependency.
//!
//! # When it runs, and what happens when it cannot
//!
//! Only for an imported file that actually contains an ACSL annotation
//! (`/*@`), so a project whose C has no contracts — every fic demo before
//! this one — never invokes Frama-C and never needs it installed.
//!
//! When it is missing or fails, the caller keeps the signatures and drops
//! the annotations: the calls stay opaque in the model, which is the
//! behaviour that preceded this module. A contract is an optimisation of
//! the model's precision, never a condition for compiling.
//!
//! The binary is `$FRAMAC` if set and present, otherwise `frama-c` on
//! `PATH`.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

/// `true` if the source has something for Frama-C to read.
///
/// `/*@` is ACSL's annotation marker and is not otherwise valid C, so this
/// has no false positives worth worrying about — and a false positive only
/// costs one Frama-C invocation whose result is empty.
pub fn has_annotations(src: &str) -> bool {
    src.contains("/*@") || src.contains("//@")
}

/// Every function's ACSL contract in `file`, keyed by function name, as
/// Frama-C normalises it.
///
/// # Errors
///
/// Frama-C missing, or exiting non-zero (an unresolvable `#include`, a
/// syntax error in a clause). The message is Frama-C's own, trimmed.
pub fn contracts(file: &Path) -> Result<HashMap<String, String>, String> {
    let binary = std::env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(&binary);
    cmd.arg("-print").arg("-no-unicode");
    // Sibling headers resolve the way the C reader resolves them.
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
    }
    cmd.arg(file);

    let out = cmd
        .output()
        .map_err(|e| format!("could not run `{binary}`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(stderr.trim().to_string());
    }
    Ok(parse_print(&String::from_utf8_lossy(&out.stdout)))
}

/// Pick the `/*@ … */` blocks out of `frama-c -print` output and attach
/// each to the function declared after it.
///
/// A block that is followed by something other than a function declarator —
/// a global's contract, a type invariant — has no function to attach to and
/// is dropped.
fn parse_print(printed: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    // The block being accumulated, and a finished block waiting for the
    // declarator it belongs to.
    let mut open: Option<Vec<String>> = None;
    let mut pending: Option<String> = None;

    for line in printed.lines() {
        let trimmed = line.trim();

        if let Some(lines) = &mut open {
            match trimmed.find("*/") {
                Some(end) => {
                    lines.push(trimmed[..end].trim().to_string());
                    pending = Some(lines.join("\n").trim().to_string());
                    open = None;
                }
                None => lines.push(trimmed.to_string()),
            }
            continue;
        }

        if let Some(block) = pending.take() {
            if trimmed.is_empty() {
                pending = Some(block);
            } else if let Some(name) = function_name(trimmed) {
                out.insert(name, block);
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("/*@") {
            match rest.find("*/") {
                Some(end) => pending = Some(rest[..end].trim().to_string()),
                None => open = Some(vec![rest.trim().to_string()]),
            }
        }
    }
    out
}

/// The function name of a C declarator line, if it is one.
///
/// Frama-C prints one declarator per line, so this only has to find the
/// identifier immediately before the parameter list: `int tally(int r)` →
/// `tally`.
fn function_name(line: &str) -> Option<String> {
    let before = line.split_once('(')?.0;
    let name: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = r"/* Generated by Frama-C */
/*@ requires 0 <= r < 5;
    ensures \result == \old(r) + 1;
    assigns \nothing; */
int tally(int r)
{
  int __retres;
  __retres = r + 1;
  return __retres;
}

/*@ requires 0 <= r;
    ensures \result == (\old(r) < 5 ? 1 : 0);
    assigns \nothing;
 */
int keep_playing(int r);

void say_ping(void);
";

    #[test]
    fn each_block_attaches_to_the_function_after_it() {
        let found = parse_print(PRINTED);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found["tally"].contains(r"ensures \result == \old(r) + 1;"));
        assert!(found["tally"].contains("requires 0 <= r < 5;"));
        assert!(found["keep_playing"].contains(r"(\old(r) < 5 ? 1 : 0)"));
        // A function with no contract gets no entry, rather than an empty one.
        assert!(!found.contains_key("say_ping"));
    }

    #[test]
    fn a_declarator_line_yields_its_name() {
        assert_eq!(function_name("int tally(int r)").as_deref(), Some("tally"));
        assert_eq!(
            function_name("void say_ping(void);").as_deref(),
            Some("say_ping")
        );
        assert_eq!(
            function_name("unsigned int *buf_at(struct S *s, int i)").as_deref(),
            Some("buf_at")
        );
        assert_eq!(function_name("int x = 3;"), None);
    }

    /// Frama-C itself, when it is installed. Skipped otherwise: the
    /// contract path is optional by design, and CI machines need not carry
    /// an OCaml toolchain to test the compiler.
    #[test]
    fn frama_c_normalises_a_real_header() {
        let binary = std::env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
        if Command::new(&binary).arg("-version").output().is_err() {
            eprintln!("skipping: `{binary}` not on PATH");
            return;
        }

        let dir = std::env::temp_dir().join("fic-framac-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let header = dir.join("io.h");
        std::fs::write(
            &header,
            "#define N 5\n\
             /*@ requires 0 <= r < N;\n\
               @ ensures \\result == r + 1;\n\
               @ assigns \\nothing;\n\
               @*/\n\
             int tally(int r);\n\
             void plain(void);\n",
        )
        .expect("write header");

        let found = contracts(&header).expect("frama-c reads the header");
        let tally = found.get("tally").expect("tally has a contract");
        // Macros are expanded and `\old` inserted: this is why fic asks
        // Frama-C rather than reading the comment itself.
        assert!(tally.contains("requires 0 <= r < 5;"), "{tally}");
        assert!(
            tally.contains(r"ensures \result == \old(r) + 1;"),
            "{tally}"
        );
        assert!(tally.contains(r"assigns \nothing;"), "{tally}");
        assert!(!found.contains_key("plain"));

        let contract = crate::foreign::c::acsl::from_foreign(
            &crate::foreign::ForeignFn {
                name: "tally".into(),
                params: vec![crate::foreign::ForeignParam {
                    name: Some("r".into()),
                    ty: crate::foreign::ForeignType::Scalar("int".into()),
                }],
                ret: crate::foreign::ForeignType::Scalar("int".into()),
                variadic: false,
                span: 0..0,
                annotations: vec![crate::foreign::Annotation {
                    text: tally.clone(),
                    span: 0..0,
                }],
                impurity: None,
            },
            &[],
        )
        .expect("the normalised contract is in fic's subset");
        assert!(contract.retval.is_some(), "a deterministic return value");
        assert!(contract.impurity.is_none(), "assigns \\nothing is pure");
    }

    #[test]
    fn annotation_markers_are_detected() {
        assert!(has_annotations("/*@ requires x; */\nint f(int x);"));
        assert!(has_annotations("//@ assigns \\nothing;"));
        assert!(!has_annotations("/* an ordinary comment */\nint f(void);"));
    }
}
