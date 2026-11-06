//! `verifyta`, the model checker: runs each UPPAAL query file against the
//! emitted XTA model and turns its output into one pass/fail row per query,
//! with a counterexample trace on a failure.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::verify::{print_row, CheckResult, Report, Verifier};

#[derive(Debug, Clone, Copy)]
pub struct ModelChecker<'a> {
    pub path: Option<&'a str>,
    pub args: &'a [String],
    /// Every query file to check, each against the same model.
    pub queries: &'a [PathBuf],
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
}

impl ModelChecker<'_> {
    pub(crate) fn check(&self, model: &Path, report: &mut Report) -> Result<()> {
        if !model.is_file() {
            report.stat("model", "result: SKIPPED (no model)");
            bail!(
                "no model at {}: run `fire build` first (`fire verify` only checks it)",
                model.display()
            );
        }
        let verifyta = self.find().inspect_err(|_| {
            report.stat("model", "result: SKIPPED (verifyta not found)");
        })?;
        report.note(format!("  ✓ Running verifyta: {}", verifyta.display()));

        let mut failed = false;
        for query in self.queries {
            failed |= !self.check_file(&verifyta, model, query, report)?;
        }
        if failed {
            bail!("one or more queries failed");
        }
        Ok(())
    }

    /// One query file against the model; whether every query held.
    fn check_file(
        &self,
        verifyta: &Path,
        model: &Path,
        query: &Path,
        report: &mut Report,
    ) -> Result<bool> {
        let q_content = std::fs::read_to_string(query)
            .with_context(|| format!("failed to read {}", query.display()))?;
        let query_texts = extract_query_texts(&q_content);
        report.note(format!("  ✓ Query file: {}", query.display()));

        // -t 0 requests "some trace" (counterexample / witness path); -u the
        // exploration statistics of each formula.
        let output = Command::new(verifyta)
            .arg("-u")
            .arg("-t")
            .arg("0")
            .arg(model)
            .arg(query)
            .args(self.args)
            .output()
            .with_context(|| format!("failed to run {}", verifyta.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        for line in stderr.lines().chain(stdout.lines()) {
            let clean = strip_ansi(line);
            if clean.contains("[error]") || clean.starts_with("License") {
                report.note(format!("  {clean}"));
            }
        }

        let results = parse_verifyta_output(&stdout, &query_texts);
        display_results(&results, report);
        if let Some(first) = results.first() {
            report.stat("model", &first.stat());
        }

        // A run that answered fewer formulas than the file holds, or none
        // (a refused licence, a crash), has proved nothing.
        if results.len() < query_texts.len() {
            report.note(format!(
                "  ✗ verifyta answered {} of {} queries",
                results.len(),
                query_texts.len()
            ));
            return Ok(false);
        }
        Ok(results.iter().all(|r| r.satisfied))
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
    stats: Stats,
}

/// verifyta's `-u` figures for one formula.
#[derive(Default)]
struct Stats {
    stored: Option<u64>,
    explored: Option<u64>,
    cpu_ms: Option<u64>,
}

impl Stats {
    /// Reads one ` -- <name> : <n> <unit>` line; false if it is not one.
    fn read(&mut self, line: &str) -> bool {
        let Some((name, value)) = line
            .trim()
            .strip_prefix("-- ")
            .and_then(|l| l.split_once(" : "))
        else {
            return false;
        };
        let slot = match name {
            "States stored" => &mut self.stored,
            "States explored" => &mut self.explored,
            "CPU user time used" => &mut self.cpu_ms,
            _ => return false,
        };
        *slot = value.split_whitespace().next().and_then(|n| n.parse().ok());
        true
    }
}

impl QueryResult {
    fn stat(&self) -> String {
        let show = |v: Option<u64>| v.map_or_else(|| "—".to_string(), |n| n.to_string());
        format!(
            "query: Q{}  result: {}  states_stored: {}  states_explored: {}  cpu_time_ms: {}",
            self.index,
            if self.satisfied {
                "SATISFIED"
            } else {
                "NOT_SATISFIED"
            },
            show(self.stats.stored),
            show(self.stats.explored),
            show(self.stats.cpu_ms),
        )
    }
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
    let mut cur_stats = Stats::default();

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
                    stats: std::mem::take(&mut cur_stats),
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
        } else if trace_state == 0 && cur_stats.read(line) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_model_is_an_error_that_names_fire_build() {
        let queries = [PathBuf::from("spec/x.q")];
        let checker = ModelChecker {
            path: None,
            args: &[],
            queries: &queries,
        };
        let err = checker
            .check(Path::new("/no/such/model.xta"), &mut Report::default())
            .unwrap_err();
        assert!(err.to_string().contains("run `fire build` first"), "{err}");
    }

    // verifyta 5.0.0 `-u -t 0`, pingpongpan, abridged.
    const OUT: &str = "\
Options for the verification:
  Generating some trace
\x1b[2K
Verifying formula 1 at demo/pingpongpan/pingpongpan.q:28
\x1b[2K -- Formula is satisfied.
 -- States stored : 77 states
 -- States explored : 78 states
 -- CPU user time used : 1 ms
 -- Virtual memory used : 33936796 KiB
 -- Resident memory used : 20344 KiB
\x1b[2K
Verifying formula 2 at demo/pingpongpan/pingpongpan.q:51
\x1b[2K -- Formula is NOT satisfied.
 -- States explored : 4 states
 -- CPU user time used : 1 ms
 -- Showing counterexample.

State:
( ping.Notified pong.Notified ChannelAutogen.Init )
ping.rounds=0
";

    #[test]
    fn statistics_are_read_per_formula() {
        let queries = ["A[] !deadlock".to_string(), "A<> p".to_string()];
        let results = parse_verifyta_output(OUT, &queries);
        assert_eq!(results.len(), 2);
        assert_eq!(
            results[0].stat(),
            "query: Q1  result: SATISFIED  states_stored: 77  states_explored: 78  cpu_time_ms: 1"
        );
        assert_eq!(
            results[1].stat(),
            "query: Q2  result: NOT_SATISFIED  states_stored: —  states_explored: 4  cpu_time_ms: 1"
        );
        assert_eq!(
            results[1].final_state.as_deref(),
            Some("( ping.Notified pong.Notified ChannelAutogen.Init )")
        );
    }
}
