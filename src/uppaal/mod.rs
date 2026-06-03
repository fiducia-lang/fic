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

use anyhow::{Context, Result};

use crate::parser::Fiducia;

use self::ir::{Nta, Template};

mod ir;
mod lower;
mod xml;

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
    let mut q = String::new();

    // ── Q1: Deadlock freedom ──────────────────────────────────────────────────
    q.push_str("/* Q1. Deadlock-freedom — the system never gets permanently stuck.\n");
    q.push_str("   NOTE: this query fails if any declared channel has a sender but no\n");
    q.push_str("   matching receiver in the process model (unmatched synchronisation). */\n");
    q.push_str("A[] not deadlock\n");

    // ── Q2: Reachability — each PD's entry process ────────────────────────────
    // Strip the pd_name prefix from the init location ID to recover
    // the process name, then emit E<> Template.ProcessName.
    let reachability: Vec<(String, String)> = nta
        .templates
        .iter()
        .filter_map(|t| {
            // Init ID: "{pd_name}_{ProcessName}" → strip until first '_' ... but
            // pd_names can themselves contain '_' (e.g. "eth_inner_Notified").
            // Locate by reversing: find location whose id == init and return its name.
            let name = loc_name(t, &t.init);
            if name == t.init {
                None // couldn't resolve
            } else {
                Some((t.name.clone(), name.to_owned()))
            }
        })
        .collect();

    if !reachability.is_empty() {
        q.push_str("\n/* Q2. Reachability — each PD can reach its entry process state.\n");
        q.push_str("   Rules out a vacuously deadlock-free model where no PD progresses. */\n");
        for (template, proc_name) in &reachability {
            writeln!(q, "E<> {template}.{proc_name}").unwrap();
        }
    }

    // ── Q3: Diode integrity — pure-receiver analysis ──────────────────────────
    let channels = global_channels(nta);
    let (senders, receivers) = channel_roles(nta);
    let sender_set: HashSet<&str> = senders.values().flatten().map(String::as_str).collect();

    let mut diode_lines: Vec<String> = Vec::new();

    for chan in &channels {
        let Some(chan_receivers) = receivers.get(chan.as_str()) else {
            continue;
        };
        let chan_senders = senders.get(chan.as_str()).cloned().unwrap_or_default();

        // Pure receivers: have c? but not c!
        let pure_receivers: Vec<&String> = chan_receivers
            .iter()
            .filter(|r| !chan_senders.contains(*r))
            .collect();

        for recv_tmpl_name in pure_receivers {
            let Some(tmpl) = nta.templates.iter().find(|t| &t.name == recv_tmpl_name) else {
                continue;
            };
            let Some(recv_state) = recv_target_name(tmpl, chan) else {
                continue;
            };

            // Find the sender template(s) for this channel.
            let sender_names = chan_senders.join(", ");

            diode_lines.push(format!(
                "/* Channel {chan}: {sender_names} → {recv_tmpl_name} (one-way).\n\
                 *  {recv_tmpl_name} has no {chan}! transitions — it is a pure receiver.\n\
                 *  Structural guarantee: information cannot flow back on this channel. */\n\
                 E<> {recv_tmpl_name}.{recv_state}"
            ));
        }
    }

    if !diode_lines.is_empty() {
        q.push_str("\n/* Q3. Channel direction / diode integrity.\n");
        q.push_str("   Each query confirms the pure-receiver endpoint can synchronise;\n");
        q.push_str("   the comment documents the structural no-backflow guarantee. */\n");
        for line in &diode_lines {
            q.push_str(line);
            q.push('\n');
        }
    }

    // ── Q4: Liveness — entry process of sender leads to entry of receiver ─────
    // For each channel c: first process of sender --> first process of receiver.
    // Expected to FAIL without explicit fairness — UPPAAL's interleaving
    // semantics admits starvation. Included to document the liveness gap.
    let mut liveness_lines: Vec<String> = Vec::new();

    for chan in &channels {
        let Some(chan_senders_list) = senders.get(chan.as_str()) else {
            continue;
        };
        let Some(chan_receivers_list) = receivers.get(chan.as_str()) else {
            continue;
        };

        for sender_name in chan_senders_list {
            // Skip templates that are also receivers (bidirectional) for liveness
            if sender_set.contains(sender_name.as_str())
                && chan_receivers_list.contains(sender_name)
            {
                continue;
            }
            let Some(send_tmpl) = nta.templates.iter().find(|t| &t.name == sender_name) else {
                continue;
            };
            let send_entry = loc_name(send_tmpl, &send_tmpl.init);

            for recv_name in chan_receivers_list {
                let Some(recv_tmpl) = nta.templates.iter().find(|t| &t.name == recv_name) else {
                    continue;
                };
                let Some(recv_state) = recv_target_name(recv_tmpl, chan) else {
                    continue;
                };

                liveness_lines.push(format!(
                    "/* {sender_name} sends on {chan}; {recv_name} should eventually receive. */\n\
                     {sender_name}.{send_entry} --> {recv_name}.{recv_state}"
                ));
            }
        }
    }

    if !liveness_lines.is_empty() {
        q.push_str("\n/* Q4. Liveness — messages sent on each channel eventually arrive.\n");
        q.push_str("   EXPECTED TO FAIL without process fairness annotations:\n");
        q.push_str("   UPPAAL's interleaving semantics admits starvation of any single PD.\n");
        q.push_str("   These queries document the gap; fairness needs scheduler modelling. */\n");
        for line in &liveness_lines {
            q.push_str(line);
            q.push('\n');
        }
    }

    q
}
