//! `fire verify` — emit a UPPAAL model via `fic`, prove the contracts of any
//! Pancake imports with `pancake2viper`, and run `verifyta` on the model.
//!
//! The two halves are one argument. `fic` declares a UPPAAL function per
//! Pancake export (`requires` as `assert`s, `ensures` as the `return`), so
//! the model is only as sound as those contracts: the code verifier
//! (`pancake2viper`, Viper/Silicon — `crate::pan2viper`) proves each Pancake
//! program against its own contracts, and the model checker (`verifyta` —
//! `crate::verifyta`) checks the system properties of the model that assumes
//! them. Either half failing fails the run — code first, since a model is
//! only worth checking once what it assumes is proved.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::fic::{find_fic, invoke_fic_xta};
use crate::pan2viper::write_pancake_programs;

pub use crate::pan2viper::{CodeVerifier, CodeVerifiers};
pub use crate::verifyta::ModelChecker;

/// A configured external verifier's binary path, resolved as configured
/// `path` → env var → PATH. `ModelChecker` and `CodeVerifier` share this
/// instead of each repeating the same lookup.
pub(crate) trait Verifier {
    fn path(&self) -> Option<&str>;
    /// Env var checked when `path()` is unset.
    fn env_var(&self) -> &'static str;
    /// Binary name looked up on PATH as the last resort.
    fn bin_name(&self) -> &'static str;
    /// Message appended when neither `path()`, `$env_var()`, nor PATH resolve it.
    fn not_found_hint(&self) -> String;

    /// This verifier's specification, when it's one external file (a model
    /// checker's query file). `None` by default: a code verifier's spec
    /// lives per-input instead (each program carries its own contract).
    fn spec(&self) -> Option<&Path> {
        None
    }

    fn find(&self) -> Result<PathBuf> {
        if let Some(p) = self.path() {
            return Ok(PathBuf::from(p));
        }
        if let Ok(path) = std::env::var(self.env_var()) {
            let p = PathBuf::from(path);
            if p.exists() {
                return Ok(p);
            }
        }
        which::which(self.bin_name()).context(self.not_found_hint())
    }
}

/// One row of a verification run's output: pass/fail, plus detail to show on
/// a failure. `verifyta::QueryResult` and `pan2viper::PancakeResult` both
/// implement this, sharing one row-rendering routine instead of each
/// re-deriving the same padded label and dimmed detail block.
pub(crate) trait CheckResult {
    /// The row's own label, e.g. `"Q1  A[] not deadlock"` or `"Pancake  ping"`.
    fn label(&self) -> String;
    fn passed(&self) -> bool;
    /// Extra lines to print, dimmed, when `passed()` is false; empty otherwise.
    fn detail(&self) -> Vec<String>;
}

pub(crate) const GREEN: &str = "\x1b[32m";
pub(crate) const RED: &str = "\x1b[31m";
pub(crate) const RESET: &str = "\x1b[0m";
pub(crate) const DIM: &str = "\x1b[2m";

/// A plain-text (no ANSI) transcript of the run, built up alongside the
/// colored stderr output, so `fire verify -o <FILE>` can save it.
#[derive(Default)]
pub(crate) struct Report {
    lines: Vec<String>,
}

impl Report {
    /// Print `msg` to stderr and record the same text in the report.
    pub(crate) fn note(&mut self, msg: impl std::fmt::Display) {
        eprintln!("{msg}");
        self.lines.push(msg.to_string());
    }

    /// Write the accumulated report to `path`, one entry per line.
    fn write_to(&self, path: &Path) -> Result<()> {
        std::fs::write(path, format!("{}\n", self.lines.join("\n")))
            .with_context(|| format!("failed to write {}", path.display()))
    }
}

/// Print one padded label + PASS/FAIL badge, and (on a failure) its detail
/// lines, dimmed on the terminal; records the same content, unstyled, in
/// `report`.
pub(crate) fn print_row(r: &impl CheckResult, report: &mut Report) {
    let width = 55usize;
    let label = r.label();
    let padding = width.saturating_sub(label.len());
    let (badge, colour) = if r.passed() {
        ("PASS", GREEN)
    } else {
        ("FAIL", RED)
    };
    eprintln!("  {label}{:padding$}  {colour}{badge}{RESET}", "");
    report
        .lines
        .push(format!("  {label}{:padding$}  {badge}", ""));
    for line in r.detail() {
        eprintln!("  {DIM}{line}{RESET}");
        report.lines.push(format!("  {line}"));
    }
}

/// A foreign language whose contracts `fic` compiles into real model logic
/// (`assert`/`return` in a declared UPPAAL function) — and therefore needs a
/// code verifier to prove before the model built on top of it can be
/// trusted. Only Pancake makes such claims today. A language whose imports
/// stay opaque in the model (C, until it gains its own contract-extraction
/// mechanism) needs no arm here: there is nothing compiled from it for a
/// verifier to prove, so its absence is correct, not unsupported.
enum ContractLanguage {
    Pancake(Vec<PathBuf>),
}

/// Every contract-bearing foreign language actually imported by the project
/// at `src`, with what a verifier needs to check for each.
fn discover_contract_languages(src: &Path, gen_dir: &Path) -> Result<Vec<ContractLanguage>> {
    let mut found = Vec::new();
    let pancake = write_pancake_programs(src, gen_dir)?;
    if !pancake.is_empty() {
        found.push(ContractLanguage::Pancake(pancake));
    }
    Ok(found)
}

// ── Entry point ───────────────────────────────────────────────────────────────

/// Emit a UPPAAL XTA model for `src` (via `fic --emit=xta`, skipped when
/// `xml_out` is already newer than every source file — incremental, like
/// `fire build`'s own image check), verify any Pancake programs against
/// their contracts, then run `verifyta` on the model and pretty-print
/// per-query results.
///
/// `xml_out` is the path written by `fic --emit=xta` (e.g. `build/foo.xml`).
/// `model_checker.query` is the user-authored query file to check.
/// `report_out`, if given, gets the same output as a plain-text file —
/// written even when the run itself fails, so a failing report is still
/// saved.
pub fn run_verify(
    src: &Path,
    xml_out: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: CodeVerifiers<'_>,
    report_out: Option<&Path>,
) -> Result<()> {
    let mut report = Report::default();
    let result = run_checks(src, xml_out, model_checker, code_verifiers, &mut report);

    if let Some(path) = report_out {
        report.write_to(path)?;
    }
    result
}

fn run_checks(
    src: &Path,
    xml_out: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: CodeVerifiers<'_>,
    report: &mut Report,
) -> Result<()> {
    // Incremental, like `fire build`'s own image check (`main::build_image`):
    // skip re-emitting the model when it's already newer than every source
    // file. `fire.toml` doesn't factor in here — nothing in it changes what
    // `fic --emit=xta` produces.
    let up_to_date = std::fs::metadata(xml_out)
        .and_then(|m| m.modified())
        .is_ok_and(|xml_mtime| {
            crate::latest_mtime_under(src).is_ok_and(|latest| xml_mtime >= latest)
        });
    if up_to_date {
        report.note(format!("  ✓ model up to date: {}", xml_out.display()));
    } else {
        let fic_bin = find_fic();
        invoke_fic_xta(&fic_bin, src, xml_out)?;
    }

    // Every contract-bearing language's claims must hold before the model
    // built on top of them is checked. `fic` wrote `<project>_types.pnk`
    // into this same directory (only when the project has `.pnk` imports);
    // concatenating each PD's imports in order is fire's own job (see
    // `crate::pan2viper`), since it is the one that knows the `.fi`-level
    // import graph — `pancake2viper` does its own `cpp`.
    let gen_dir = src.join("build/gen");
    for lang in discover_contract_languages(src, &gen_dir)? {
        match lang {
            ContractLanguage::Pancake(programs) => code_verifiers
                .pancake
                .unwrap_or_default()
                .verify_pancake(&programs, &gen_dir, report)?,
        }
    }

    model_checker.check(xml_out, report)
}
