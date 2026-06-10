//! `fire verify` — emit a UPPAAL model via `fic` and run `verifyta` on it.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::fic::{find_fic, invoke_fic_xta};

// ── Entry point ───────────────────────────────────────────────────────────────

/// Emit a UPPAAL XTA model for `src` (via `fic --emit=xta`), then run
/// `verifyta` on it and pretty-print per-query results.
///
/// `xml_out` is the path written by `fic --emit=xta` (e.g. `build/foo.xml`).
/// `query_path` overrides the default companion `.q` file.
/// `verifyta_path` overrides `$VERIFYTA` / PATH lookup.
/// `extra_args` are appended after the model and query file arguments.
pub fn run_verify(
    src: &Path,
    xml_out: &Path,
    query_path: Option<&Path>,
    verifyta_path: Option<&str>,
    extra_args: &[String],
) -> Result<()> {
    let fic_bin = find_fic();
    invoke_fic_xta(&fic_bin, src, xml_out)?;

    let default_q = xml_out.with_extension("q");
    let q_path = query_path.unwrap_or(&default_q);

    let q_content = std::fs::read_to_string(q_path)
        .with_context(|| format!("failed to read {}", q_path.display()))?;
    let query_texts = extract_query_texts(&q_content);

    let verifyta = find_verifyta(verifyta_path)?;
    eprintln!("  ✓ Running verifyta: {}", verifyta.display());

    // -t 0 requests "some trace" (counterexample / witness path).
    let output = Command::new(&verifyta)
        .arg("-t")
        .arg("0")
        .arg(xml_out)
        .arg(q_path)
        .args(extra_args)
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
