//! `fire verify` — emit a UPPAAL model via `fic`, prove the contracts of any
//! Pancake imports with `pancake2viper`, and run `verifyta` on the model.
//!
//! The two halves are one argument. `fic` declares a UPPAAL function per
//! Pancake export (`requires` as `assert`s, `ensures` as the `return`), so
//! the model is only as sound as those contracts: the code verifier
//! (`pancake2viper`, Viper/Silicon) proves each Pancake program against its
//! own contracts, and the model checker (`verifyta`) checks the system
//! properties of the model that assumes them. Either half failing fails the
//! run — code first, since a model is only worth checking once what it
//! assumes is proved.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::fic::{find_fic, invoke_fic_xta};
use crate::pancake::write_pancake_programs;

/// The high-level verifier: checks the model's own design-level properties.
/// Today's one backend is `verifyta`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModelChecker<'a> {
    /// Path to the model checker binary; falls back to `$VERIFYTA`, then PATH.
    pub path: Option<&'a str>,
    /// Extra flags appended after the model and query arguments.
    pub args: &'a [String],
}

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

/// A configured external verifier's binary path, with one resolution order
/// (the configured `path`, then an env var, then PATH). `ModelChecker` and
/// `CodeVerifier` share this instead of each repeating the same three-step
/// lookup.
trait Verifier {
    fn path(&self) -> Option<&str>;
    /// Env var checked when `path()` is unset.
    fn env_var(&self) -> &'static str;
    /// Binary name looked up on PATH as the last resort.
    fn bin_name(&self) -> &'static str;
    /// Message appended when neither `path()`, `$env_var()`, nor PATH resolve it.
    fn not_found_hint(&self) -> String;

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

impl Verifier for ModelChecker<'_> {
    fn path(&self) -> Option<&str> {
        self.path
    }
    fn env_var(&self) -> &'static str {
        "VERIFYTA"
    }
    fn bin_name(&self) -> &'static str {
        "verifyta"
    }
    fn not_found_hint(&self) -> String {
        "verifyta not found — set `path` in [verify], $VERIFYTA, or add it to PATH".to_string()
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
        "pancake2viper not found, but this project imports Pancake — set `path` in \
         [verify.code_verifier], $PANCAKE2VIPER, or add it to PATH. The UPPAAL model assumes \
         the contracts it proves, so the run cannot be trusted without it"
            .to_string()
    }
}

impl ModelChecker<'_> {
    /// Run `verifyta` on `xml_out` against every query in `q_path`,
    /// pretty-print per-query results, and fail if any query is not
    /// satisfied.
    fn check(&self, xml_out: &Path, q_path: &Path) -> Result<()> {
        let q_content = std::fs::read_to_string(q_path)
            .with_context(|| format!("failed to read {}", q_path.display()))?;
        let query_texts = extract_query_texts(&q_content);

        let verifyta = self.find()?;
        eprintln!("  ✓ Running verifyta: {}", verifyta.display());

        // -t 0 requests "some trace" (counterexample / witness path).
        let output = Command::new(&verifyta)
            .arg("-t")
            .arg("0")
            .arg(xml_out)
            .arg(q_path)
            .args(self.args)
            .output()
            .with_context(|| format!("failed to run {}", verifyta.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        for line in stderr.lines() {
            let clean = strip_ansi(line);
            if clean.contains("[error]") {
                eprintln!("  {clean}");
            }
        }

        let results = parse_verifyta_output(&stdout, &query_texts);
        display_results(&results);

        if results.iter().any(|r| !r.satisfied) {
            bail!("one or more queries failed");
        }
        Ok(())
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
    fn verify_pancake(&self, programs: &[PathBuf], gen_dir: &Path) -> Result<()> {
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

            let label = format!("Pancake  {pd}");
            let padding = 55usize.saturating_sub(label.len());
            if output.status.success() {
                eprintln!("  {label}{:padding$}  {GREEN}PASS{RESET}", "");
            } else {
                eprintln!("  {label}{:padding$}  {RED}FAIL{RESET}", "");
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                for line in stdout
                    .lines()
                    .chain(stderr.lines())
                    .rev()
                    .take(12)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                {
                    if !line.trim().is_empty() {
                        eprintln!("  {DIM}    {line}{RESET}");
                    }
                }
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

// ── Entry point ───────────────────────────────────────────────────────────────

/// Emit a UPPAAL XTA model for `src` (via `fic --emit=xta`), verify any
/// Pancake programs against their contracts, then run `verifyta` on the model
/// and pretty-print per-query results.
///
/// `xml_out` is the path written by `fic --emit=xta` (e.g. `build/foo.xml`).
/// `q_path` is the user-authored query file to check.
pub fn run_verify(
    src: &Path,
    xml_out: &Path,
    q_path: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: CodeVerifiers<'_>,
) -> Result<()> {
    let fic_bin = find_fic();
    invoke_fic_xta(&fic_bin, src, xml_out)?;

    // The contracts the model assumes must hold of the Pancake code, proved
    // before the model built on top of them is checked. `fic` wrote
    // `<project>_types.pnk` into this same directory (only when the project
    // has `.pnk` imports); concatenating each PD's imports in order is
    // fire's own job (see `crate::pancake`), since it is the one that knows
    // the `.fi`-level import graph — `pancake2viper` does its own `cpp`.
    let gen_dir = src.join("build/gen");
    let pancake = write_pancake_programs(src, &gen_dir)?;
    if !pancake.is_empty() {
        code_verifiers
            .pancake
            .unwrap_or_default()
            .verify_pancake(&pancake, &gen_dir)?;
    }

    model_checker.check(xml_out, q_path)
}

// ── Pancake contract verification ─────────────────────────────────────────────

/// The protection domain a concatenated program belongs to.
fn pd_of(program: &Path) -> String {
    program
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(crate::pancake::CONCATENATED_SUFFIX))
        .unwrap_or("?")
        .to_string()
}

// ── Query text extraction ─────────────────────────────────────────────────────

fn extract_query_texts(q: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut in_block = false;
    for line in q.lines() {
        let t = line.trim();
        if in_block {
            if t.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if t.starts_with("/*") {
            if !t.contains("*/") {
                in_block = true;
            }
            continue;
        }
        if t.starts_with('*') || t.starts_with("//") || t.is_empty() {
            continue;
        }
        texts.push(t.to_owned());
    }
    texts
}

// ── verifyta output parsing ───────────────────────────────────────────────────

struct QueryResult {
    index: usize,
    text: String,
    satisfied: bool,
    trace: Vec<String>,
    final_state: Option<String>,
}

fn strip_ansi(s: &str) -> &str {
    s.trim_start_matches("\x1b[2K")
}

fn parse_verifyta_output(stdout: &str, query_texts: &[String]) -> Vec<QueryResult> {
    let mut results: Vec<QueryResult> = Vec::new();
    let mut cur_index: Option<usize> = None;
    let mut cur_satisfied = false;
    let mut cur_trace: Vec<String> = Vec::new();
    let mut cur_final: Option<String> = None;

    // Trace parsing micro-states:
    //   0 = not in a trace
    //   1 = in trace, waiting for "State:"
    //   2 = in trace, saw "State:", waiting for "( locations )" line
    //   3 = in trace, have locations, waiting for variable line to pass
    //   4 = in trace, saw "Transition:", waiting for "src->tgt" line
    let mut trace_state: u8 = 0;

    macro_rules! flush {
        () => {
            if let Some(idx) = cur_index {
                let text = query_texts
                    .get(idx.saturating_sub(1))
                    .cloned()
                    .unwrap_or_else(|| format!("formula {idx}"));
                results.push(QueryResult {
                    index: idx,
                    text,
                    satisfied: cur_satisfied,
                    trace: std::mem::take(&mut cur_trace),
                    final_state: cur_final.take(),
                });
            }
        };
    }

    for raw in stdout.lines() {
        let line = strip_ansi(raw);
        let trimmed = line.trim();

        if let Some(rest) = line.strip_prefix("Verifying formula ") {
            flush!();
            cur_index = rest
                .split_once(" at ")
                .and_then(|(n, _)| n.trim().parse().ok());
            cur_satisfied = false;
            cur_trace.clear();
            cur_final = None;
            trace_state = 0;
        } else if line.contains("Formula is satisfied") {
            cur_satisfied = true;
            trace_state = 0;
        } else if line.contains("Formula is NOT satisfied") {
            cur_satisfied = false;
            trace_state = 0;
        } else if line.contains("Showing witness trace") || line.contains("Showing counterexample")
        {
            trace_state = 1;
        } else {
            match trace_state {
                1 if trimmed == "State:" => trace_state = 2,
                2 if trimmed.starts_with('(') => {
                    cur_final = Some(trimmed.to_owned());
                    trace_state = 3;
                }
                3 if !trimmed.is_empty() => {
                    trace_state = 1;
                }
                1 if trimmed == "Transition:" => trace_state = 4,
                4 if trimmed.contains("->") && trimmed.contains('{') => {
                    if let Some(step) = format_transition(line) {
                        cur_trace.push(step);
                    }
                    trace_state = 1;
                }
                _ => {}
            }
        }
    }
    flush!();
    results
}

fn format_transition(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let (edge, meta) = trimmed.split_once(" {")?;
    let meta = meta.trim_end_matches('}').trim();
    let (src, tgt) = edge.split_once("->")?;

    let parts: Vec<&str> = meta.splitn(3, ',').map(str::trim).collect();
    let sync = parts.get(1).copied().unwrap_or("tau");
    let update = parts.get(2).copied().unwrap_or("1");

    let mut annotation = String::new();
    if sync != "tau" {
        annotation = format!("  [{sync}]");
    }
    if update != "1" {
        if annotation.is_empty() {
            annotation = format!("  [{update}]");
        } else {
            annotation.push_str(", ");
            annotation.push_str(update);
        }
    }

    Some(format!("{src} → {tgt}{annotation}"))
}

// ── Display ───────────────────────────────────────────────────────────────────

const GREEN: &str = "\x1b[32m";
const RED: &str = "\x1b[31m";
const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";

fn display_results(results: &[QueryResult]) {
    eprintln!();
    let width = 55usize;
    for r in results {
        let label = format!("Q{}  {}", r.index, r.text);
        let padding = width.saturating_sub(label.len());
        let (badge, colour) = if r.satisfied {
            ("PASS", GREEN)
        } else {
            ("FAIL", RED)
        };
        eprintln!("  {label}{:padding$}  {colour}{badge}{RESET}", "");

        if !r.satisfied {
            if r.trace.is_empty() {
                eprintln!("  {DIM}  (property unreachable — no counterexample trace){RESET}");
            } else {
                eprintln!("  {DIM}  Trace ({} steps):{RESET}", r.trace.len());
                for step in &r.trace {
                    eprintln!("  {DIM}    {step}{RESET}");
                }
                if let Some(ref state) = r.final_state {
                    let locs = state.trim_start_matches('(').trim_end_matches(')').trim();
                    eprintln!("  {DIM}    ↯ stuck at: {locs}{RESET}");
                }
            }
        }
    }
    eprintln!();
}
