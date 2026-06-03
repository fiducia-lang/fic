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

/// Emit a UPPAAL model, run `verifyta` on it, and pretty-print the results.
///
/// Requires `$VERIFYTA` env var or `verifyta` on `$PATH`.
/// `query_path` overrides the default companion `.q` file.
pub fn verify(fiducia: &Fiducia, xml_path: &str, query_path: Option<&Path>) -> Result<()> {
    // Emit model + default query file.
    emit(fiducia, xml_path)?;

    let xml = Path::new(xml_path);
    let default_q = xml.with_extension("q");
    let q = query_path.unwrap_or(&default_q);

    let verifyta = find_verifyta()?;
    eprintln!("  ✓ Running verifyta: {}", verifyta.display());

    let output = Command::new(&verifyta)
        .arg(xml)
        .arg(q)
        .output()
        .with_context(|| format!("failed to run {}", verifyta.display()))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Print warnings/errors from stderr, filtering ANSI cursor-clear sequences.
    for line in stderr.lines() {
        let clean = line.trim_start_matches("\x1b[2K");
        if clean.contains("[warning]") || clean.contains("[error]") {
            eprintln!("  {clean}");
        }
    }

    // Parse and pretty-print per-query results from stdout.
    let mut any_fail = false;
    for line in stdout.lines() {
        let clean = line.trim_start_matches("\x1b[2K");
        if clean.starts_with("Verifying formula") {
            // "Verifying formula N at path:line"
            let formula_info = clean
                .strip_prefix("Verifying formula ")
                .and_then(|s| s.split_once(" at "))
                .map_or_else(|| clean.to_owned(), |(n, loc)| format!("Q{n} ({loc})"));
            print!("  {formula_info} … ");
        } else if clean.contains("-- Formula is satisfied") {
            println!("\x1b[32m✓ satisfied\x1b[0m");
        } else if clean.contains("-- Formula is NOT satisfied") {
            println!("\x1b[31m✗ NOT satisfied\x1b[0m");
            any_fail = true;
        } else if clean.contains("[error]") {
            eprintln!("  {clean}");
        }
    }

    if any_fail {
        bail!("one or more queries failed");
    }
    Ok(())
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
