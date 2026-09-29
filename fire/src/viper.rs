//! Pancake contract verification: `pancake2viper` (Viper/Silicon) proves
//! each Pancake program against its own `requires`/`ensures` contracts —
//! what the UPPAAL model built on top of them assumes.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, Verifier};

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
        "pancake2viper not found, but this project imports Pancake — set `path` in \
         [verify.code_verifier], $PANCAKE2VIPER, or add it to PATH. The UPPAAL model assumes \
         the contracts it proves, so the run cannot be trusted without it"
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
    pub(crate) fn verify_pancake(&self, programs: &[PathBuf], gen_dir: &Path) -> Result<()> {
        let tool = self.find()?;
        eprintln!("  ✓ Running pancake2viper: {}", tool.display());

        let mut failures = Vec::new();
        eprintln!();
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
            print_row(&result);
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
        .and_then(|n| n.strip_suffix(crate::pancake::CONCATENATED_SUFFIX))
        .unwrap_or("?")
        .to_string()
}
