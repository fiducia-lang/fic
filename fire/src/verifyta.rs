//! `verifyta`, the model checker: runs the UPPAAL query file against the
//! emitted XTA model and turns its output into one pass/fail row per query,
//! with a counterexample trace on a failure.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, Report, Verifier};

/// The high-level verifier: checks the model's own design-level properties.
/// Today's one backend is `verifyta`.
#[derive(Debug, Clone, Copy)]
pub struct ModelChecker<'a> {
    /// Path to the model checker binary; falls back to `$VERIFYTA`, then PATH.
    pub path: Option<&'a str>,
    /// Extra flags appended after the model and query arguments.
    pub args: &'a [String],
    /// The user-authored query file to check the model against.
    pub query: &'a Path,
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
        "verifyta not found — set `path` in [verify.model_checker], $VERIFYTA, or add it to PATH"
            .to_string()
    }
    fn spec(&self) -> Option<&Path> {
        Some(self.query)
    }
}

impl ModelChecker<'_> {
    /// Run `verifyta` on `xml_out` against every query in `self.query`,
    /// pretty-print per-query results, and fail if any query is not
    /// satisfied.
    pub(crate) fn check(&self, xml_out: &Path, report: &mut Report) -> Result<()> {
        let q_content = std::fs::read_to_string(self.query)
            .with_context(|| format!("failed to read {}", self.query.display()))?;
        let query_texts = extract_query_texts(&q_content);

        let verifyta = self.find()?;
        report.note(format!("  ✓ Running verifyta: {}", verifyta.display()));
        if let Some(spec) = self.spec() {
            report.note(format!("  ✓ Query file: {}", spec.display()));
        }

        // -t 0 requests "some trace" (counterexample / witness path).
        let output = Command::new(&verifyta)
            .arg("-t")
            .arg("0")
            .arg(xml_out)
            .arg(self.query)
            .args(self.args)
            .output()
            .with_context(|| format!("failed to run {}", verifyta.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        for line in stderr.lines() {
            let clean = strip_ansi(line);
            if clean.contains("[error]") {
                report.note(format!("  {clean}"));
            }
        }

        let results = parse_verifyta_output(&stdout, &query_texts);
        display_results(&results, report);

        if results.iter().any(|r| !r.satisfied) {
            bail!("one or more queries failed");
        }
        Ok(())
    }
}

fn display_results(results: &[QueryResult], report: &mut Report) {
    report.note("");
    for r in results {
        print_row(r, report);
    }
    report.note("");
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

impl CheckResult for QueryResult {
    fn label(&self) -> String {
        format!("Q{}  {}", self.index, self.text)
    }

    fn passed(&self) -> bool {
        self.satisfied
    }

    fn detail(&self) -> Vec<String> {
        if self.satisfied {
            return Vec::new();
        }
        if self.trace.is_empty() {
            return vec!["  (property unreachable — no counterexample trace)".to_string()];
        }
        let mut lines = vec![format!("  Trace ({} steps):", self.trace.len())];
        lines.extend(self.trace.iter().map(|s| format!("    {s}")));
        if let Some(ref state) = self.final_state {
            let locs = state.trim_start_matches('(').trim_end_matches(')').trim();
            lines.push(format!("    ↯ stuck at: {locs}"));
        }
        lines
    }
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
