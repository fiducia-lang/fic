//! `fire verify` — emit a UPPAAL model via `fic`, prove the contracts of any
//! Pancake imports with `pancake2viper`, and run `verifyta` on the model.
//!
//! The two halves are one argument. A Pancake function's `ensures` clause is
//! what `fic` substitutes into the model for a call to it, so the model is
//! only as sound as those contracts: `pancake2viper` (Viper/Silicon) proves
//! each Pancake program against its own contracts, and `verifyta` checks the
//! system properties of the model that assumes them. Either half failing
//! fails the run.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::fic::{find_fic, invoke_fic_xta};

/// Suffix `fic` gives the preprocessed Pancake program of each PD that
/// imports `.pnk`, inside the generated-sources directory.
const PANCAKE_SUFFIX: &str = "_pancake.pnk";

/// External tools `fire verify` drives.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tools<'a> {
    /// `verifyta` binary; falls back to `$VERIFYTA`, then PATH.
    pub verifyta: Option<&'a str>,
    /// Extra flags appended after verifyta's model and query arguments.
    pub verifyta_args: &'a [String],
    /// `cake` binary, passed to `fic` as `CAKE_ML` (needed to read the
    /// contracts of `.pnk` imports).
    pub cake: Option<&'a str>,
    /// `pancake2viper` binary; falls back to `$PANCAKE2VIPER`, then PATH.
    pub pancake2viper: Option<&'a str>,
    /// Viper shared-memory model handed to `pancake2viper -m`, relative to
    /// the project source directory.
    pub pancake_model: Option<&'a str>,
}

// ── Entry point ───────────────────────────────────────────────────────────────

/// Emit a UPPAAL XTA model for `src` (via `fic --emit=xta`), verify any
/// Pancake programs against their contracts, then run `verifyta` on the model
/// and pretty-print per-query results.
///
/// `xml_out` is the path written by `fic --emit=xta` (e.g. `build/foo.xml`).
/// `q_path` is the user-authored query file to check.
pub fn run_verify(src: &Path, xml_out: &Path, q_path: &Path, tools: Tools<'_>) -> Result<()> {
    let fic_bin = find_fic();
    invoke_fic_xta(&fic_bin, src, xml_out, tools.cake)?;

    // The contracts the model assumes must hold of the Pancake code.
    let pancake = pancake_programs(xml_out)?;
    if !pancake.is_empty() {
        let model = match tools.pancake_model {
            Some(m) => {
                let path = src.join(m);
                if !path.is_file() {
                    bail!(
                        "[verify] pancake_model = {m:?} not found at {}",
                        path.display()
                    );
                }
                Some(path)
            }
            None => None,
        };
        verify_pancake(&pancake, tools.pancake2viper, model.as_deref())?;
    }

    let q_content = std::fs::read_to_string(q_path)
        .with_context(|| format!("failed to read {}", q_path.display()))?;
    let query_texts = extract_query_texts(&q_content);

    let verifyta = find_verifyta(tools.verifyta)?;
    eprintln!("  ✓ Running verifyta: {}", verifyta.display());

    // -t 0 requests "some trace" (counterexample / witness path).
    let output = Command::new(&verifyta)
        .arg("-t")
        .arg("0")
        .arg(xml_out)
        .arg(q_path)
        .args(tools.verifyta_args)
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

// ── verifyta discovery ────────────────────────────────────────────────────────

/// Locate the `verifyta` binary.
///
/// Resolution order: `toml_path` (from `[verify] path`) → `$VERIFYTA` → PATH.
fn find_verifyta(toml_path: Option<&str>) -> Result<std::path::PathBuf> {
    if let Some(p) = toml_path {
        return Ok(std::path::PathBuf::from(p));
    }
    if let Ok(path) = std::env::var("VERIFYTA") {
        let p = std::path::PathBuf::from(path);
        if p.exists() {
            return Ok(p);
        }
    }
    which::which("verifyta")
        .context("verifyta not found — set `path` in [verify], $VERIFYTA, or add it to PATH")
}

/// Locate the `pancake2viper` binary.
///
/// Resolution order: `toml_path` (from `[verify] pancake2viper`) →
/// `$PANCAKE2VIPER` → PATH. Absence is an error, never a skip: the UPPAAL
/// model assumes the contracts this tool proves, so silently not running it
/// would report a verified system on unverified code.
fn find_pancake2viper(toml_path: Option<&str>) -> Result<PathBuf> {
    if let Some(p) = toml_path {
        return Ok(PathBuf::from(p));
    }
    if let Ok(path) = std::env::var("PANCAKE2VIPER") {
        let p = PathBuf::from(path);
        if p.exists() {
            return Ok(p);
        }
    }
    which::which("pancake2viper").context(
        "pancake2viper not found, but this project imports Pancake — set `pancake2viper` in \
         [verify], $PANCAKE2VIPER, or add it to PATH. The UPPAAL model assumes the contracts \
         it proves, so the run cannot be trusted without it",
    )
}

// ── Pancake contract verification ─────────────────────────────────────────────

/// The preprocessed Pancake programs `fic` wrote next to the model: one
/// `<pd>_pancake.pnk` per PD that imports `.pnk`, in sorted order.
fn pancake_programs(xml_out: &Path) -> Result<Vec<PathBuf>> {
    let gen_dir = xml_out
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("gen");
    let Ok(entries) = std::fs::read_dir(&gen_dir) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry
            .with_context(|| format!("failed to read {}", gen_dir.display()))?
            .path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(PANCAKE_SUFFIX))
        {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// The protection domain a preprocessed program belongs to.
fn pd_of(program: &Path) -> String {
    program
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(PANCAKE_SUFFIX))
        .unwrap_or("?")
        .to_string()
}

/// Run `pancake2viper verify` on each Pancake program and print one row per
/// PD. Fails if any program does not meet its contracts.
fn verify_pancake(
    programs: &[PathBuf],
    tool_path: Option<&str>,
    model: Option<&Path>,
) -> Result<()> {
    let tool = find_pancake2viper(tool_path)?;
    match model {
        Some(m) => eprintln!(
            "  ✓ Running pancake2viper: {} (shared-memory model {})",
            tool.display(),
            m.display()
        ),
        None => eprintln!("  ✓ Running pancake2viper: {}", tool.display()),
    }

    let mut failures = Vec::new();
    eprintln!();
    for program in programs {
        let pd = pd_of(program);
        let mut cmd = Command::new(&tool);
        cmd.arg("verify");
        if let Some(m) = model {
            cmd.arg("-m").arg(m);
        }
        let output = cmd
            .arg(program)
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
            "pancake2viper could not prove the contracts of: {} — the UPPAAL model assumes them, \
             so its result would not hold of the code",
            failures.join(", ")
        )
    }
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
