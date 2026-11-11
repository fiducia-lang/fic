//! Prove a project's ACSL with Frama-C, as `pan2viper` proves its Viper.
//!
//! `fic` extracts each C function's contract for the model; nothing in that
//! step checks the contract against the code. Frama-C's WP plugin does, so
//! `fire verify` runs it first — the model assumes what it proves.
//!
//! `verify` sends only the files that carry an annotation (`verify.rs`'s
//! gate): a project's other C is opaque in the model and has nothing to
//! check.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, CodeVerifier, Report, Verifier};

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
    /// Run Frama-C's WP plugin over each annotated file, with `include` on
    /// the include path.
    ///
    /// # Errors
    ///
    /// Frama-C missing, or a file whose contracts it cannot prove — in
    /// which case the model's assumptions do not hold of the code and the
    /// run stops before the model checker.
    pub(crate) fn verify(
        &self,
        files: &[PathBuf],
        include: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let tool = self.find().inspect_err(|_| {
            report.stat(
                "contracts",
                &format!(
                    "result: SKIPPED (frama-c not found)  files: {}",
                    files.len()
                ),
            );
        })?;
        report.note(format!("  ✓ Running frama-c: {}", tool.display()));
        report.note("");

        let mut failed = 0usize;
        let mut goals = (0usize, 0usize);
        for file in files {
            let mut cmd = Command::new(&tool);
            // `-wp-rte` and the prover are the project's call, through `args`.
            cmd.arg("-wp");
            if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
                cmd.arg(format!("-cpp-extra-args=-I{}", dir.display()));
            }
            // `gen/types.h`, which `fic` wrote there.
            cmd.arg(format!("-cpp-extra-args=-I{}", include.display()));
            // Frama-C's libc defines `bool` only up to C17, and GCC 15
            // preprocesses as C23 by default.
            cmd.arg("-cpp-extra-args=-std=c17");
            cmd.args(self.0.args).arg(file);

            let output = cmd
                .output()
                .with_context(|| format!("failed to run {}", tool.display()))?;
            let ok = output.status.success() && !goals_unproved(&output.stdout);
            if !ok {
                failed += 1;
            }
            let (proved, total) = goals_proved(&output.stdout);
            goals.0 += proved;
            goals.1 += total;
            print_row(
                &FramaCResult {
                    file: file_label(file),
                    ok,
                    tail: if ok { Vec::new() } else { tail(&output) },
                },
                report,
            );
        }

        // WP's own count, so a run that proved nothing reads as 0/0.
        report.stat(
            "contracts",
            &format!(
                "result: {}  files: {}  goals: {}/{}",
                if failed == 0 { "PASS" } else { "FAIL" },
                files.len(),
                goals.0,
                goals.1
            ),
        );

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
/// so the summary is what decides, not the status. `Unknown` is a goal the
/// prover could neither prove nor refute (an RTE goal Qed cannot discharge,
/// say), which is unproved all the same.
fn goals_unproved(stdout: &[u8]) -> bool {
    String::from_utf8_lossy(stdout).lines().any(|l| {
        l.contains("Unproved")
            || l.contains("Timeout")
            || l.contains("Failed")
            || l.contains("Unknown")
    })
}

/// WP's summary, `[wp] Proved goals:   a / b`, summed over its occurrences.
fn goals_proved(stdout: &[u8]) -> (usize, usize) {
    let mut proved = 0;
    let mut total = 0;
    for line in String::from_utf8_lossy(stdout).lines() {
        let Some(rest) = line.split("Proved goals:").nth(1) else {
            continue;
        };
        let mut parts = rest.split('/').map(|p| p.trim().parse::<usize>().ok());
        if let (Some(Some(a)), Some(Some(b))) = (parts.next(), parts.next()) {
            proved += a;
            total += b;
        }
    }
    (proved, total)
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
    fn wp_goal_counts_are_summed_from_its_summary_lines() {
        assert_eq!(
            goals_proved(b"[wp] Proved goals:    2 / 3\n[wp] Unproved: tally_ensures\n"),
            (2, 3)
        );
        assert_eq!(
            goals_proved(b"[wp] Proved goals:   1 / 1\n[wp] Proved goals:    3 / 3\n"),
            (4, 4)
        );
        assert_eq!(goals_proved(b"[kernel] Parsing x.c\n"), (0, 0));
    }

    #[test]
    fn an_unproved_goal_fails_even_on_a_zero_exit() {
        assert!(goals_unproved(
            b"[wp] Proved goals:    2 / 3\n[wp] Unproved: tally_ensures\n"
        ));
        assert!(!goals_unproved(b"[wp] Proved goals:    3 / 3\n"));
        assert!(goals_unproved(
            b"[wp] [Unknown] typed_tally_assert_rte_signed_overflow (Qed)\n[wp] Proved goals:    8 / 9\n  Unknown:         1\n"
        ));
    }
}
