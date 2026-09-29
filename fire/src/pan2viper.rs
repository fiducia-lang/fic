//! `pancake2viper`: concatenate a project's Pancake imports into the per-PD
//! program it expects, then run `pancake2viper verify` to prove each one
//! against the `requires`/`ensures` contracts declared in its own source.
//!
//! `fic` reads a `.pnk` file's exported signatures and contracts straight
//! off the source — no preprocessing, no toolchain (see `fic::foreign::pnk`).
//! `pancake2viper` is pickier: it wants one PD's imports in declaration
//! order, as a single program. Checked directly against its source
//! (`pancake2viper/src/pancake/parser.rs`'s `get_sexprs`): it already pipes
//! whatever it's given through `cpp -P -C` itself before parsing, and its
//! own README documents the multi-file idiom as `cat foo.pnk bar.pnk |
//! pancake2viper verify -` — concatenation is the caller's job, expansion
//! is pancake2viper's. `fire` used to run its own `cpp` pass first; that
//! was a redundant second preprocessing of already-preprocessed text, not
//! a need pancake2viper actually has, so `fire` now only concatenates and
//! leaves `#include`/`#define` untouched for pancake2viper's own `cpp` to
//! expand. (Its internal `cpp` call passes no `-I` flags, so a quoted
//! `#include "<project>_types.pnk"` only resolves via the current-directory
//! fallback — `verify_pancake` below runs `pancake2viper` from the
//! generated-sources directory for exactly this reason.)
//!
//! Discovering which `.fi` files import which `.pnk` files is a light text
//! scan, not a `fic` parse: `fire` never links against the compiler, only
//! shells out to it (see `fic.rs`), and this is the one place that needs to
//! know an import's *path*, not its meaning.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, Report, Verifier};

// ── Concatenating a project's Pancake imports ─────────────────────────────────

/// Suffix of the concatenated per-PD Pancake program `fire` writes to the
/// generated-sources directory: `<pd>_pancake.pnk`. This is what
/// `pancake2viper` is run on — `#include`/`#define` still unexpanded, that's
/// its own `cpp` pass to do.
pub const CONCATENATED_SUFFIX: &str = "_pancake.pnk";

/// Concatenate every PD's `.pnk` imports, in declaration order, and write
/// `<pd>_pancake.pnk` into `gen_dir` (created if missing). Returns the
/// written paths, in PD name order. A project with no `.pnk` imports writes
/// nothing and returns an empty list — no toolchain is touched.
///
/// # Errors
///
/// A `.pnk` import that does not exist.
pub fn write_pancake_programs(src_dir: &Path, gen_dir: &Path) -> Result<Vec<PathBuf>> {
    let by_pd = discover_pnk_imports(src_dir)?;
    if by_pd.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;

    let mut out = Vec::new();
    for (pd, imports) in by_pd {
        let mut text = String::new();
        for rel in &imports {
            let file = src_dir.join(rel);
            let source = fs::read_to_string(&file)
                .with_context(|| format!("failed to read Pancake import {}", file.display()))?;
            text.push_str(&source);
            if !text.ends_with('\n') {
                text.push('\n');
            }
        }
        let concat = gen_dir.join(format!("{pd}{CONCATENATED_SUFFIX}"));
        fs::write(&concat, &text)
            .with_context(|| format!("failed to write {}", concat.display()))?;
        out.push(concat);
    }
    out.sort();
    Ok(out)
}

/// Every `.fi` file's `import "*.pnk" as alias;` paths, in source order, PD
/// name from the file stem (fic's own convention).
fn discover_pnk_imports(src_dir: &Path) -> Result<Vec<(String, Vec<String>)>> {
    let mut out = Vec::new();
    let entries =
        fs::read_dir(src_dir).with_context(|| format!("failed to read {}", src_dir.display()))?;
    let mut fi_files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "fi"))
        .collect();
    fi_files.sort();

    for fi in fi_files {
        let pd = fi
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("?")
            .to_string();
        let content =
            fs::read_to_string(&fi).with_context(|| format!("failed to read {}", fi.display()))?;
        let imports = pnk_import_paths(&content);
        if !imports.is_empty() {
            out.push((pd, imports));
        }
    }
    Ok(out)
}

/// The `.pnk` paths named by `import "X.pnk" as alias;` lines, in order.
fn pnk_import_paths(fi_source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in fi_source.lines() {
        let t = line.trim();
        let Some(rest) = t.strip_prefix("import") else {
            continue;
        };
        let Some(open) = rest.find('"') else { continue };
        let rest = &rest[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let path = &rest[..close];
        if Path::new(path).extension().is_some_and(|e| e == "pnk") {
            out.push(path.to_string());
        }
    }
    out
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

/// One Pancake program's `pancake2viper verify` outcome.
struct PancakeResult {
    pd: String,
    ok: bool,
    /// The tool's last output lines, kept only on a failure.
    tail: Vec<String>,
}

impl CheckResult for PancakeResult {
    fn label(&self) -> String {
        format!("Pancake  {}", self.pd)
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

impl CodeVerifier<'_> {
    /// Run `pancake2viper verify` on each Pancake program and print one row
    /// per PD. Fails if any program does not meet its contracts.
    ///
    /// Run from `gen_dir` (each `program` lives directly inside it, so a bare
    /// file name resolves) rather than fire's own working directory:
    /// `pancake2viper` pipes its input through its own `cpp -P -C` with no
    /// `-I` flags (checked against its source), so a quoted `#include
    /// "<project>_types.pnk"` only resolves via cpp's current-directory
    /// fallback — and that generated header lives in `gen_dir` too.
    pub(crate) fn verify_pancake(
        &self,
        programs: &[PathBuf],
        gen_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let tool = self.find()?;
        report.note(format!("  ✓ Running pancake2viper: {}", tool.display()));

        let mut failures = Vec::new();
        report.note("");
        for program in programs {
            let pd = pd_of(program);
            let file_name = program
                .file_name()
                .with_context(|| format!("{} has no file name", program.display()))?;
            let output = Command::new(&tool)
                .arg("verify")
                .arg(file_name)
                .args(self.args)
                .current_dir(gen_dir)
                .output()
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

            let result = PancakeResult {
                pd: pd.clone(),
                ok,
                tail,
            };
            print_row(&result, report);
            if !ok {
                failures.push(pd);
            }
        }

        if failures.is_empty() {
            Ok(())
        } else {
            bail!(
                "pancake2viper could not prove the contracts of: {} — the UPPAAL model assumes \
                 them, so its result would not hold of the code",
                failures.join(", ")
            )
        }
    }
}

/// The protection domain a concatenated program belongs to.
fn pd_of(program: &Path) -> String {
    program
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(CONCATENATED_SUFFIX))
        .unwrap_or("?")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pnk_imports_and_ignores_others() {
        let src = "import \"pingpong.pnk\" as io;\n\
                   import \"c/util.h\" as util;\n\
                   // import \"nope.pnk\" as skip;\n\
                   import \"driver.rs\" as drv;\n";
        assert_eq!(pnk_import_paths(src), vec!["pingpong.pnk".to_string()]);
    }

    /// `#include`/`#define` survive untouched — expanding them is
    /// `pancake2viper`'s own `cpp` pass, not `fire`'s, since running `cpp`
    /// here too would just preprocess already-preprocessed text a second
    /// time (verified against `pancake2viper`'s real source this session:
    /// its `get_sexprs` already pipes its input through `cpp -P -C`).
    #[test]
    fn concatenation_leaves_includes_and_defines_unexpanded() {
        let dir = std::env::temp_dir().join(format!("fire-pancake-test-{}", std::process::id()));
        let gen_dir = dir.join("gen");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ping.fi"),
            "import \"a.pnk\" as io;\nimport \"b.pnk\" as io2;\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("a.pnk"),
            "#include \"types.pnk\"\nexport fun 1 f() { return ROUNDS; }\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.pnk"), "export fun 1 g() { return 0; }\n").unwrap();

        let written = write_pancake_programs(&dir, &gen_dir).unwrap();
        assert_eq!(written, vec![gen_dir.join("ping_pancake.pnk")]);
        let text = std::fs::read_to_string(&written[0]).unwrap();
        assert!(text.contains("#include \"types.pnk\""), "{text}");
        assert!(text.contains("return ROUNDS;"), "{text}");
        // Both imports present, `a.pnk` before `b.pnk` (declaration order).
        assert!(
            text.find("f()").unwrap() < text.find("g()").unwrap(),
            "{text}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }
}
