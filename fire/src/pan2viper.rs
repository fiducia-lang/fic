//! `pancake2viper`: concatenate every `.pnk` file the project has into the
//! one program it expects, piped to `pancake2viper verify -` on stdin, to
//! prove it against the `requires`/`ensures` contracts declared in its own
//! source.
//!
//! `fic` reads a `.pnk` file's exported signatures and contracts straight
//! off the source — no preprocessing, no toolchain (see `fic::foreign::pnk`).
//! `pancake2viper` is pickier: it wants every `.pnk` file in one combined
//! program, and its CLI takes exactly one input (a file or stdin). Checked
//! directly against its source (`pancake2viper/src/pancake/parser.rs`'s
//! `get_sexprs`): it already pipes whatever it's given through `cpp -P -C`
//! itself before parsing, and its own README documents the multi-file idiom
//! as `cat foo.pnk bar.pnk | pancake2viper verify -` — concatenation is the
//! caller's job, expansion is pancake2viper's. `fire` follows that idiom
//! directly: concatenate in memory, pipe to stdin, no intermediate file. (Its
//! internal `cpp` call passes no `-I` flags, so a quoted `#include
//! "<project>_types.pnk"` only resolves via the current-directory fallback —
//! `verify_pancake` below runs `pancake2viper` from the generated-sources
//! directory, where `fic` already wrote that header, for exactly this
//! reason; piping via stdin rather than a named file doesn't change this,
//! since cpp never sees a "including file" path either way.)

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use crate::project::Sources;
use crate::verify::{print_row, CheckResult, Report, Verifier};

// ── Concatenating a project's Pancake files ───────────────────────────────────

/// Concatenate every `.pnk` file the project has (`sources.foreign["pnk"]`)
/// into the one program `pancake2viper` expects. `None` when the project has
/// no `.pnk` files — no toolchain is touched.
///
/// Every discovered `.pnk` file is concatenated together regardless of which
/// `.fi` (if any) imports it — `Sources` catalogs foreign files by
/// extension, not by import graph (see `project::Sources`).
pub fn pancake_source(sources: &Sources) -> Result<Option<String>> {
    let Some(pnk_files) = sources.foreign.get("pnk") else {
        return Ok(None);
    };
    if pnk_files.is_empty() {
        return Ok(None);
    }

    let mut text = String::new();
    for file in pnk_files {
        let source = fs::read_to_string(file)
            .with_context(|| format!("failed to read Pancake source {}", file.display()))?;
        text.push_str(&source);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    Ok(Some(text))
}

// ── Proving the contracts ─────────────────────────────────────────────────────

/// A low-level, code-level verifier: proves a foreign implementation's own
/// contracts (what the model checker assumes). Today's one producer is
/// `pancake2viper` (Viper/Silicon) for Pancake.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodeVerifier<'a> {
    /// Path to the code verifier binary; falls back to its own env var, then PATH.
    pub path: Option<&'a str>,
    /// Extra flags appended after the code verifier's own arguments.
    pub args: &'a [String],
}

/// Every code verifier `fire verify` may drive, one per foreign language.
/// Only Pancake exists today; a second language adds a field here, not a
/// redesign.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodeVerifiers<'a> {
    pub pancake: Option<CodeVerifier<'a>>,
}

impl<'a> CodeVerifiers<'a> {
    /// Build from the project's `[[verify.code_verifier]]` list, matching
    /// each entry to its field by `language`. The "pancake" string lives
    /// here, next to the field it fills, rather than at the config call site.
    pub fn from_sections(sections: &'a [crate::config::CodeVerifierSection]) -> Self {
        let pancake = sections
            .iter()
            .find(|c| c.language == "pancake")
            .map(|c| CodeVerifier {
                path: c.path.as_deref(),
                args: c.args.as_slice(),
            });
        CodeVerifiers { pancake }
    }
}

impl Verifier for CodeVerifier<'_> {
    fn path(&self) -> Option<&str> {
        self.path
    }
    fn env_var(&self) -> &'static str {
        "PANCAKE2VIPER"
    }
    fn bin_name(&self) -> &'static str {
        "pancake2viper"
    }
    fn not_found_hint(&self) -> String {
        "pancake2viper not found, but this project imports Pancake — set `path` in a \
         [[verify.code_verifier]] entry (language = \"pancake\"), $PANCAKE2VIPER, or add it to \
         PATH. The UPPAAL model assumes the contracts it proves, so the run cannot be trusted \
         without it"
            .to_string()
    }
}

/// The project's combined Pancake program's `pancake2viper verify` outcome.
struct PancakeResult {
    ok: bool,
    /// The tool's last output lines, kept only on a failure.
    tail: Vec<String>,
}

impl CheckResult for PancakeResult {
    fn label(&self) -> String {
        "Pancake".to_string()
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

impl CodeVerifier<'_> {
    /// Run `pancake2viper verify -` on `source` (piped to its stdin) and
    /// print one row for it. Fails if it does not meet its contracts.
    ///
    /// Run from `gen_dir` rather than fire's own working directory:
    /// `pancake2viper` pipes its input through its own `cpp -P -C` with no
    /// `-I` flags (checked against its source), so a quoted `#include
    /// "<project>_types.pnk"` only resolves via cpp's current-directory
    /// fallback — and that generated header lives in `gen_dir`.
    pub(crate) fn verify_pancake(
        &self,
        source: &str,
        gen_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let tool = self.find()?;
        report.note(format!("  ✓ Running pancake2viper: {}", tool.display()));
        report.note("");

        let mut child = Command::new(&tool)
            .arg("verify")
            .arg("-")
            .args(self.args)
            .current_dir(gen_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to run {}", tool.display()))?;

        child
            .stdin
            .take()
            .expect("stdin requested as piped")
            .write_all(source.as_bytes())
            .with_context(|| format!("failed to write to {}'s stdin", tool.display()))?;

        let output = child
            .wait_with_output()
            .with_context(|| format!("failed to run {}", tool.display()))?;

        let ok = output.status.success();
        let tail = if ok {
            Vec::new()
        } else {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            stdout
                .lines()
                .chain(stderr.lines())
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };

        print_row(&PancakeResult { ok, tail }, report);

        if ok {
            Ok(())
        } else {
            bail!(
                "pancake2viper could not prove the project's Pancake contracts — the UPPAAL \
                 model assumes them, so its result would not hold of the code"
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `#include`/`#define` survive untouched — expanding them is
    /// `pancake2viper`'s own `cpp` pass, not `fire`'s, since running `cpp`
    /// here too would just preprocess already-preprocessed text a second
    /// time (verified against `pancake2viper`'s real source this session:
    /// its `get_sexprs` already pipes its input through `cpp -P -C`).
    #[test]
    fn concatenation_leaves_includes_and_defines_unexpanded() {
        let dir = std::env::temp_dir().join(format!("fire-pancake-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("proj.fis"), "").unwrap();
        std::fs::write(
            dir.join("a.pnk"),
            "#include \"types.pnk\"\nexport fun 1 f() { return ROUNDS; }\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.pnk"), "export fun 1 g() { return 0; }\n").unwrap();

        let sources = Sources::discover(&dir.join("fire.toml"), &dir).unwrap();
        let text = pancake_source(&sources)
            .unwrap()
            .expect("pnk files present");
        assert!(text.contains("#include \"types.pnk\""), "{text}");
        assert!(text.contains("return ROUNDS;"), "{text}");
        // Both files present; concatenation order isn't guaranteed or
        // meaningful (pancake2viper's own parser builds the whole program's
        // symbol table before checking bodies, so declaration order across
        // files doesn't affect correctness).
        assert!(text.contains("f()"), "{text}");
        assert!(text.contains("g()"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }
}
