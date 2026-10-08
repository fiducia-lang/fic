//! Frama-C, driven for its ACSL.
//!
//! libclang gives fic a C function's signature but not its contract: Clang
//! has no ACSL, and the annotations sit in comments it discards. Frama-C is
//! C's contract front end, so fic asks it rather than re-implementing one —
//! and asks for its *parsed object*, not for text. The `fic-acsl` plugin
//! (`fic-acsl/` in this repository) runs inside Frama-C after parsing and
//! typing and prints every function's specification as one JSON object: the
//! `Cil_types` logic AST, node by node, under its constructor names. fic
//! reads that line from the pipe and lowers it in [`super::acsl`]. Nothing
//! is re-parsed, and the plugin decides nothing.
//!
//! # When it runs, and what happens when it cannot
//!
//! Only for an imported file that actually contains an ACSL annotation
//! (`/*@`), so a project whose C has no contracts — every fic demo before
//! this one — never invokes Frama-C and never needs it installed.
//!
//! When it is missing or fails, the caller keeps the signatures and drops
//! the contracts: the calls stay opaque in the model, which is the behaviour
//! that preceded this module. A contract is an optimisation of the model's
//! precision, never a condition for compiling.
//!
//! The binary is `$FRAMAC` if set, otherwise `frama-c` on `PATH`. The
//! plugin is Frama-C's to find once installed (`dune install` in
//! `fic-acsl/` puts it in the plugins site, auto-loaded); `$FIC_ACSL_PLUGIN`,
//! a path to a built `fic_acsl.cmxs`, loads an uninstalled build instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::acsl::FnSpec;

/// `true` if the source has something for Frama-C to read.
///
/// `/*@` is ACSL's annotation marker and is not otherwise valid C, so this
/// has no false positives worth worrying about — and a false positive only
/// costs one Frama-C invocation whose result is empty.
pub fn has_annotations(src: &str) -> bool {
    src.contains("/*@") || src.contains("//@")
}

/// What the plugin prints: every function with a user-written specification.
#[derive(Deserialize)]
struct Dump {
    functions: Vec<FnSpec>,
}

/// Every function's user-written ACSL specification in `file`, keyed by
/// function name, as Frama-C parsed and typed it.
///
/// # Errors
///
/// Frama-C missing; the plugin not installed; or Frama-C exiting non-zero
/// (an unresolvable `#include`, a syntax error in a clause). The message is
/// Frama-C's own, trimmed, with the plugin's README named where that is the
/// cause.
pub fn contracts(file: &Path, includes: &[PathBuf]) -> Result<HashMap<String, FnSpec>, String> {
    match run(
        file,
        includes,
        std::env::var("FIC_ACSL_PLUGIN").ok().as_deref(),
    ) {
        // `$FIC_ACSL_PLUGIN` left set after `dune install`: the installed
        // copy was auto-loaded first, and Frama-C refuses a second load. The
        // installed one serves.
        Err(e) if e.contains("already loaded") => run(file, includes, None),
        other => other,
    }
}

fn run(
    file: &Path,
    includes: &[PathBuf],
    plugin: Option<&str>,
) -> Result<HashMap<String, FnSpec>, String> {
    let binary = std::env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(&binary);
    cmd.arg("-quiet").arg("-no-unicode");
    if let Some(plugin) = plugin {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json");
    // Sibling headers resolve the way the C reader resolves them.
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
    }
    // And generated ones (`<project>_types.h`) where the driver wrote them.
    for dir in includes {
        cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
    }
    cmd.arg(file);

    let out = cmd
        .output()
        .map_err(|e| format!("could not run `{binary}`: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let log = format!("{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
        let log = log.trim();
        if log.contains("-fic-acsl-json") && log.contains("unknown") {
            return Err(format!(
                "the fic-acsl plugin is not installed (see fic-acsl/README.md): {log}"
            ));
        }
        return Err(log.to_string());
    }
    // The plugin's object is the last line; anything before it is Frama-C's log.
    let json = stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| {
            "frama-c printed no contract JSON — is the fic-acsl plugin installed? \
             (see fic-acsl/README.md)"
                .to_string()
        })?;
    let dump: Dump = serde_json::from_str(json).map_err(|e| format!("fic-acsl JSON: {e}"))?;
    Ok(dump
        .functions
        .into_iter()
        .map(|f| (f.name.clone(), f))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "#define N 5\n\
         /*@ requires 0 <= r < N;\n\
           @ ensures \\result == r + 1;\n\
           @ assigns \\nothing;\n\
           @*/\n\
         int tally(int r);\n\
         /*@ ensures 0 <= \\result <= 1; */\n\
         int poll(void);\n\
         void plain(void);\n";

    /// Frama-C with the plugin, when both are installed. Skipped otherwise:
    /// the contract path is optional by design, and CI machines need not
    /// carry an OCaml toolchain to test the compiler.
    #[test]
    fn frama_c_hands_over_its_typed_specifications() {
        let dir = std::env::temp_dir().join("fic-framac-test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let header = dir.join("io.h");
        std::fs::write(&header, HEADER).expect("write header");

        let found = match contracts(&header, &[]) {
            Ok(found) => found,
            Err(e) if e.contains("could not run") || e.contains("fic-acsl plugin") => {
                eprintln!("skipping: {e}");
                return;
            }
            Err(e) => panic!("frama-c failed: {e}"),
        };
        assert!(!found.contains_key("plain"), "no specification, no entry");

        let tally = found.get("tally").expect("tally has a specification");
        assert_eq!(tally.params, ["r"]);
        // Frama-C has normalised: the macro is expanded, `\old` inserted.
        let b = &tally.behaviors[0];
        assert_eq!(b.requires[0].text, "0 <= r < 5");
        assert_eq!(b.ensures[0].text, r"\result == \old(r) + 1");
        assert!(matches!(&b.assigns, crate::foreign::c::acsl::Assigns::Writes(w) if w.is_empty()));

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
            },
            tally,
            &[],
        )
        .expect("the typed specification is in fic's subset");
        assert!(contract.retval.is_some(), "a deterministic return value");
        assert!(contract.impurity.is_none(), "assigns \\nothing is pure");

        let poll = found.get("poll").expect("poll has a specification");
        assert_eq!(poll.behaviors[0].ensures.len(), 1);
    }

    #[test]
    fn annotation_markers_are_detected() {
        assert!(has_annotations("/*@ requires x; */\nint f(int x);"));
        assert!(has_annotations("//@ assigns \\nothing;"));
        assert!(!has_annotations("/* an ordinary comment */\nint f(void);"));
    }
}
