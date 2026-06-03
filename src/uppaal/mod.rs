//! UPPAAL timed-automata emit mode.
//!
//! Lowers the validated `Fiducia` AST to a UPPAAL Network of Timed
//! Automata (NTA), serialises it to flat-system-1.5 XML, and writes a
//! companion `.q` query file.
//!
//! Pipeline placement (parallel to `dot` / `xml` / `img`, bypassing
//! `sdf.rs` since UPPAAL is a verification artefact):
//!
//! ```text
//! discover → parse → validate → typecheck → lower → emit
//!                                          └────→ uppaal::emit
//! ```
//!
//! See issue #102 for the full translation scheme.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::parser::Fiducia;

use self::ir::{Nta, Template};

mod ir;
mod lower;
mod xml;

/// Locate the `verifyta` binary.
///
/// Checks `$VERIFYTA` first, then falls back to `verifyta` on `$PATH`.
fn find_verifyta() -> Result<std::path::PathBuf> {
    if let Ok(path) = std::env::var("VERIFYTA") {
        let p = std::path::PathBuf::from(path);
        if p.exists() {
            return Ok(p);
        }
    }
    which::which("verifyta")
        .context("verifyta not found — set $VERIFYTA=/path/to/verifyta or add it to PATH")
}

// ── Verify output types ──────────────────────────────────────────────────────

struct QueryResult {
    index: usize,
    text: String,
    satisfied: bool,
    /// Compact transition steps from the witness/counterexample trace.
    /// Empty when verifyta produced no trace (e.g. unsatisfiable E<>).
    trace: Vec<String>,
    /// Final locations in the last state (for deadlock display).
    final_state: Option<String>,
}

// ── Emit + verify ────────────────────────────────────────────────────────────

/// Emit a UPPAAL model, run `verifyta` on it, and pretty-print the results.
///
/// Requires `$VERIFYTA` env var or `verifyta` on `$PATH`.
/// `query_path` overrides the default companion `.q` file.
pub fn verify(fiducia: &Fiducia, xml_path: &str, query_path: Option<&Path>) -> Result<()> {
    emit(fiducia, xml_path)?;

    let xml = Path::new(xml_path);
    let default_q = xml.with_extension("q");
    let q_path = query_path.unwrap_or(&default_q);

    let q_content = std::fs::read_to_string(q_path)
        .with_context(|| format!("failed to read {}", q_path.display()))?;
    let query_texts = extract_query_texts(&q_content);

    let verifyta = find_verifyta()?;
    eprintln!("  ✓ Running verifyta: {}", verifyta.display());

    // -t 0 requests "some trace" (counterexample / witness path).
    let output = Command::new(&verifyta)
        .arg("-t")
        .arg("0")
        .arg(xml)
        .arg(q_path)
        .output()
        .with_context(|| format!("failed to run {}", verifyta.display()))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Emit only model errors from stderr (suppress warnings about no-op guards).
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

// ── Query text extraction ────────────────────────────────────────────────────

/// Extract the CTL expressions from a `.q` file, skipping `/* */` comments.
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

fn strip_ansi(s: &str) -> &str {
    s.trim_start_matches("\x1b[2K")
}

/// Parse verifyta stdout into one `QueryResult` per formula.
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
            trace_state = 1; // entering trace
        } else {
            match trace_state {
                1 if trimmed == "State:" => trace_state = 2,
                2 if trimmed.starts_with('(') => {
                    // Every State: block updates cur_final; the last one is
                    // the deadlock / witness state at the end of the trace.
                    cur_final = Some(trimmed.to_owned());
                    trace_state = 3;
                }
                3 if !trimmed.is_empty() => {
                    // Variable line — skip it, then watch for Transition: or State:
                    trace_state = 1;
                }
                1 if trimmed == "Transition:" => trace_state = 4,
                4 if trimmed.contains("->") && trimmed.contains('{') => {
                    if let Some(step) = format_transition(line) {
                        cur_trace.push(step);
                    }
                    trace_state = 1; // back to waiting for next State:
                }
                _ => {}
            }
        }
    }
    // cur_final already holds the last State: locations block.
    flush!();
    results
}

/// Format one verifyta transition line into a compact human-readable string.
///
/// Input: `  eth_outer.Handle_eth->eth_outer.L1 { 1, tau, handle_irq() }`
/// Output: `eth_outer.Handle_eth → eth_outer.L1   [handle_irq()]`
fn format_transition(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let (edge, meta) = trimmed.split_once(" {")?;
    let meta = meta.trim_end_matches('}').trim();
    let (src, tgt) = edge.split_once("->")?;

    // meta is "priority, sync_or_tau, update_or_1"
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
        // Pad to align pass/fail column.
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
                    // Strip outer parens: "( a b c )" → "a b c"
                    let locs = state.trim_start_matches('(').trim_end_matches(')').trim();
                    eprintln!("  {DIM}    ↯ stuck at: {locs}{RESET}");
                }
            }
        }
    }
    eprintln!();
}

/// Emit a UPPAAL model (`<output>.xml`) and a companion query file
/// (`<output>.q`) for the given Fiducia project.
///
/// The query file contains:
///
/// - **Q1** `A[] not deadlock` — headline safety check.
/// - **Q2** `E<> T.P` for every PD's entry process — each PD can
///   make progress (model is non-vacuous).
/// - **Q3** Channel direction / diode integrity — for every channel
///   where one endpoint is a *pure receiver* (has `c?` but no `c!`
///   transitions in its UPPAAL template), a reachability query
///   confirms that endpoint can actually synchronise on the channel,
///   and a comment documents the structural one-way guarantee.
/// - **Q4** Liveness — `sender --> receiver` for each channel's
///   entry process pair. Expected to fail in UPPAAL without explicit
///   fairness annotations (interleaving semantics can starve any PD).
pub fn emit(fiducia: &Fiducia, xml_path: &str) -> Result<()> {
    let nta = lower::lower(fiducia);
    let xml_string = xml::serialize(&nta);
    std::fs::write(xml_path, xml_string)
        .with_context(|| format!("Failed to write UPPAAL XML to {xml_path}"))?;

    let q_path = Path::new(xml_path).with_extension("q");
    let q_string = build_query_file(&nta);
    std::fs::write(&q_path, q_string)
        .with_context(|| format!("Failed to write query file to {}", q_path.display()))?;

    Ok(())
}

// ── Query helpers ────────────────────────────────────────────────────────────

/// Resolve a location ID to its display name within `template`.
fn loc_name<'a>(template: &'a Template, id: &'a str) -> &'a str {
    template
        .locations
        .iter()
        .find(|l| l.id == id)
        .map_or(id, |s| s.name.as_str())
}

/// Parse the list of global channel names (skip TODO comments).
fn global_channels(nta: &Nta) -> Vec<String> {
    nta.global_declarations
        .iter()
        .filter(|d| d.starts_with("chan "))
        .filter_map(|d| {
            d.strip_prefix("chan ")
                .and_then(|s| s.strip_suffix(';'))
                .map(str::to_owned)
        })
        .collect()
}

/// For each global channel, collect the template names that act as
/// senders (`c!`) and receivers (`c?`).
fn channel_roles(nta: &Nta) -> (HashMap<String, Vec<String>>, HashMap<String, Vec<String>>) {
    let mut senders: HashMap<String, Vec<String>> = HashMap::new();
    let mut receivers: HashMap<String, Vec<String>> = HashMap::new();
    for template in &nta.templates {
        for t in &template.transitions {
            if let Some(sync) = &t.sync {
                if let Some(chan) = sync.strip_suffix('!') {
                    senders
                        .entry(chan.to_owned())
                        .or_default()
                        .push(template.name.clone());
                } else if let Some(chan) = sync.strip_suffix('?') {
                    receivers
                        .entry(chan.to_owned())
                        .or_default()
                        .push(template.name.clone());
                }
            }
        }
    }
    // Deduplicate
    for v in senders.values_mut() {
        let s: HashSet<_> = v.drain(..).collect();
        v.extend(s);
    }
    for v in receivers.values_mut() {
        let s: HashSet<_> = v.drain(..).collect();
        v.extend(s);
    }
    (senders, receivers)
}

/// Find the display name of the *target* location of the first
/// transition in `template` that synchronises on `chan?`.
/// Returns the source name if none is found (e.g. init state).
fn recv_target_name<'a>(template: &'a Template, chan: &str) -> Option<&'a str> {
    let label = format!("{chan}?");
    template
        .transitions
        .iter()
        .find(|t| t.sync.as_deref() == Some(&label))
        .map(|t| loc_name(template, &t.target))
}

// ── Build the full .q file ───────────────────────────────────────────────────

/// Build the `.q` query file contents from the lowered NTA.
fn build_query_file(nta: &Nta) -> String {
    // UPPAAL queries reference process *instance* names (snake_case, from the
    // `system` section), not template names (CamelCase). Build the mapping once.
    let inst: HashMap<&str, &str> = nta
        .templates
        .iter()
        .zip(nta.system_processes.iter())
        .map(|(t, i)| (t.name.as_str(), i.as_str()))
        .collect();

    // Convert template-keyed channel maps to instance-keyed maps for output.
    let (senders_by_tmpl, receivers_by_tmpl) = channel_roles(nta);
    let to_inst = |map: &HashMap<String, Vec<String>>| -> HashMap<String, Vec<String>> {
        map.iter()
            .map(|(chan, tmpls)| {
                let insts = tmpls
                    .iter()
                    .filter_map(|t| inst.get(t.as_str()).map(|s| (*s).to_owned()))
                    .collect();
                (chan.clone(), insts)
            })
            .collect()
    };
    let senders = to_inst(&senders_by_tmpl);
    let receivers = to_inst(&receivers_by_tmpl);
    let channels = global_channels(nta);

    let mut q = String::new();

    // Q1: Deadlock freedom
    q.push_str("/* Q1. Deadlock-freedom — the system never gets permanently stuck.\n");
    q.push_str("   NOTE: this query fails if any declared channel has a sender but no\n");
    q.push_str("   matching receiver in the process model (unmatched synchronisation). */\n");
    q.push_str("A[] not deadlock\n");

    // Q2: Reachability
    let reachability: Vec<(String, String)> = nta
        .templates
        .iter()
        .zip(nta.system_processes.iter())
        .filter_map(|(t, i)| {
            let name = loc_name(t, &t.init);
            (name != t.init).then(|| (i.clone(), name.to_owned()))
        })
        .collect();
    if !reachability.is_empty() {
        q.push_str("\n/* Q2. Reachability — each PD can reach its entry process state.\n");
        q.push_str("   Rules out a vacuously deadlock-free model where no PD progresses. */\n");
        for (i, p) in &reachability {
            writeln!(q, "E<> {i}.{p}").unwrap();
        }
    }

    // Q3: Diode integrity
    append_diode_queries(&mut q, nta, &channels, &senders, &receivers);

    // Q4: Liveness
    append_liveness_queries(&mut q, nta, &channels, &senders, &receivers);

    q
}

/// Append Q3 per-channel pure-receiver reachability queries.
fn append_diode_queries(
    q: &mut String,
    nta: &Nta,
    channels: &[String],
    senders: &HashMap<String, Vec<String>>,
    receivers: &HashMap<String, Vec<String>>,
) {
    let mut lines: Vec<String> = Vec::new();
    for chan in channels {
        let Some(chan_recv) = receivers.get(chan.as_str()) else {
            continue;
        };
        let chan_send = senders.get(chan.as_str()).cloned().unwrap_or_default();
        for recv_inst in chan_recv.iter().filter(|r| !chan_send.contains(*r)) {
            let tmpl_idx = nta.system_processes.iter().position(|s| s == recv_inst);
            let Some(tmpl) = tmpl_idx.and_then(|i| nta.templates.get(i)) else {
                continue;
            };
            let Some(state) = recv_target_name(tmpl, chan) else {
                continue;
            };
            let senders_str = chan_send.join(", ");
            lines.push(format!(
                "/* Channel {chan}: {senders_str} → {recv_inst} (one-way).\n\
                 *  {recv_inst} has no {chan}! transitions — it is a pure receiver.\n\
                 *  Structural guarantee: information cannot flow back on this channel. */\n\
                 E<> {recv_inst}.{state}"
            ));
        }
    }
    if !lines.is_empty() {
        q.push_str("\n/* Q3. Channel direction / diode integrity.\n");
        q.push_str("   Each query confirms the pure-receiver endpoint can synchronise;\n");
        q.push_str("   the comment documents the structural no-backflow guarantee. */\n");
        for l in &lines {
            q.push_str(l);
            q.push('\n');
        }
    }
}

/// Append Q4 liveness queries (`sender.entry --> receiver.recv_state`).
fn append_liveness_queries(
    q: &mut String,
    nta: &Nta,
    channels: &[String],
    senders: &HashMap<String, Vec<String>>,
    receivers: &HashMap<String, Vec<String>>,
) {
    let sender_set: HashSet<&str> = senders.values().flatten().map(String::as_str).collect();
    let mut lines: Vec<String> = Vec::new();
    for chan in channels {
        let Some(send_list) = senders.get(chan.as_str()) else {
            continue;
        };
        let Some(recv_list) = receivers.get(chan.as_str()) else {
            continue;
        };
        for send_inst in send_list {
            if sender_set.contains(send_inst.as_str()) && recv_list.contains(send_inst) {
                continue; // skip bidirectional
            }
            let sidx = nta.system_processes.iter().position(|s| s == send_inst);
            let Some(stmpl) = sidx.and_then(|i| nta.templates.get(i)) else {
                continue;
            };
            let send_entry = loc_name(stmpl, &stmpl.init);
            for recv_inst in recv_list {
                let ridx = nta.system_processes.iter().position(|s| s == recv_inst);
                let Some(rtmpl) = ridx.and_then(|i| nta.templates.get(i)) else {
                    continue;
                };
                let Some(recv_state) = recv_target_name(rtmpl, chan) else {
                    continue;
                };
                lines.push(format!(
                    "/* {send_inst} sends on {chan}; {recv_inst} should eventually receive. */\n\
                     {send_inst}.{send_entry} --> {recv_inst}.{recv_state}"
                ));
            }
        }
    }
    if !lines.is_empty() {
        q.push_str("\n/* Q4. Liveness — messages sent on each channel eventually arrive.\n");
        q.push_str("   EXPECTED TO FAIL without process fairness annotations:\n");
        q.push_str("   UPPAAL's interleaving semantics admits starvation of any single PD.\n");
        q.push_str("   These queries document the gap; fairness needs scheduler modelling. */\n");
        for l in &lines {
            q.push_str(l);
            q.push('\n');
        }
    }
}
