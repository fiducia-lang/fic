//! Prove a project's ACSL with Frama-C, as `pan2viper` proves its Viper.
//!
//! `fic` extracts each C function's contract for the model; nothing in that
//! step checks the contract against the code. Frama-C's WP plugin does, so
//! `fire verify` runs it first — the model assumes what it proves.
//!
//! Only files that actually carry an annotation are sent: a project's other
//! C is opaque in the model and has nothing to check.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, CodeVerifier, Report, Verifier};

/// The annotated C files of a project, in discovery order.
///
/// A file with no `/*@` has no contract to prove — the same gate `fic`'s
/// own reader applies before invoking Frama-C.
pub fn annotated_sources(files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for file in files {
        let source = fs::read_to_string(file)
            .with_context(|| format!("failed to read C source {}", file.display()))?;
        if source.contains("/*@") || source.contains("//@") {
            out.push(file.clone());
        }
    }
    Ok(out)
}

struct FramaCResult {
    file: String,
    ok: bool,
    tail: Vec<String>,
}

impl CheckResult for FramaCResult {
    fn label(&self) -> String {
        format!("ACSL: {}", self.file)
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

/// Frama-C's WP plugin, run with a `[[verify.code_verifier]]` entry's settings.
pub(crate) struct FramaC<'a>(pub CodeVerifier<'a>);

impl Verifier for FramaC<'_> {
    fn path(&self) -> Option<&str> {
        self.0.path
    }
    fn env_var(&self) -> &'static str {
        "FRAMAC"
    }
    fn bin_name(&self) -> &'static str {
        "frama-c"
    }
    fn not_found_hint(&self) -> String {
        "frama-c not found, but this project imports annotated C — set `path` in a \
         [[verify.code_verifier]] entry (language = \"c\"), $FRAMAC, or add it to PATH. The \
         UPPAAL model assumes the contracts it proves, so the run cannot be trusted without it"
            .to_string()
    }
}

impl FramaC<'_> {
    /// Run Frama-C's WP plugin over each annotated file.
    ///
    /// # Errors
    ///
    /// Frama-C missing, or a file whose contracts it cannot prove — in
    /// which case the model's assumptions do not hold of the code and the
    /// run stops before the model checker.
    pub(crate) fn verify(&self, files: &[PathBuf], report: &mut Report) -> Result<()> {
        let tool = self.find()?;
        report.note(format!("  ✓ Running frama-c: {}", tool.display()));
        report.note("");

        let mut failed = 0usize;
        for file in files {
            let mut cmd = Command::new(&tool);
            cmd.arg("-wp").arg("-wp-rte");
            if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
                cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
            }
            cmd.args(self.0.args).arg(file);

            let output = cmd
                .output()
                .with_context(|| format!("failed to run {}", tool.display()))?;
            let ok = output.status.success() && !goals_unproved(&output.stdout);
            if !ok {
                failed += 1;
            }
            print_row(
                &FramaCResult {
                    file: file_label(file),
                    ok,
                    tail: if ok { Vec::new() } else { tail(&output) },
                },
                report,
            );
        }

        if failed == 0 {
            Ok(())
        } else {
            bail!(
                "frama-c could not prove the project's ACSL contracts — the UPPAAL model assumes \
                 them, so its result would not hold of the code"
            )
        }
    }
}

/// Frama-C's WP plugin reports unproved goals on stdout and still exits 0,
/// so the summary line is what decides, not the status.
fn goals_unproved(stdout: &[u8]) -> bool {
    String::from_utf8_lossy(stdout)
        .lines()
        .any(|l| l.contains("Unproved") || l.contains("Timeout") || l.contains("Failed"))
}

fn file_label(file: &Path) -> String {
    file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

fn tail(output: &std::process::Output) -> Vec<String> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_annotated_files_are_sent() {
        let dir = std::env::temp_dir().join("fire-framac-test");
        std::fs::create_dir_all(&dir).unwrap();
        let with = dir.join("with.h");
        let without = dir.join("without.h");
        std::fs::write(&with, "/*@ assigns \\nothing; */\nint f(void);\n").unwrap();
        std::fs::write(&without, "/* plain */\nint g(void);\n").unwrap();

        let found = annotated_sources(&[with.clone(), without]).unwrap();
        assert_eq!(found, vec![with]);
    }

    #[test]
    fn an_unproved_goal_fails_even_on_a_zero_exit() {
        assert!(goals_unproved(
            b"[wp] Proved goals:    2 / 3\n[wp] Unproved: tally_ensures\n"
        ));
        assert!(!goals_unproved(b"[wp] Proved goals:    3 / 3\n"));
    }
}
