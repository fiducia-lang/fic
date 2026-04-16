//! UPPAAL timed automata model generator for Fiducia systems.
//!
//! Generates a UPPAAL XML model (`.xml`) encoding the sDDF three-phase signalling
//! protocol.  Each protection domain becomes a UPPAAL timed automaton with five states.
//!
//! # sDDF Three-Phase Signalling Protocol
//!
//! The protocol governs when components notify neighbours, preventing both missed
//! wake-ups (deadlock) and redundant notifications (performance waste):
//!
//! 1. **Processing** — component wakes, atomically drains all input rings and
//!    produces output on all output rings.
//! 2. **Registration** — all input rings are now empty; component sets the
//!    `want_notify` flag on every input channel before sleeping.
//! 3. **Double-check** — after setting flags, component re-reads each input ring.
//!    If any ring is non-empty (producer raced ahead), re-enter Processing instead
//!    of sleeping.  This closes the registration race window.
//!
//! On the producer side: after placing an item in an output ring, check the
//! receiver's `want_notify` flag.  If set, deliver a notification and clear the
//! flag.  This guarantees liveness: if the receiver registered before the producer
//! wrote, the producer sends exactly one notification.
//!
//! # Automaton States
//!
//! ```text
//! Idle ──[notif recv]──→ Processing ──→ Notify ──→ Register ──→ DoubleCheck
//!  ↑                                                               |
//!  └──────────[all inputs empty]──────────────────────────────────┘
//!                                     [any input non-empty]──→ Processing
//! ```
//!
//! # Stub-Neighbour Decomposition
//!
//! The generated model includes every component from the CoreFi description.
//! For per-component deadlock verification (matching the Spin baseline), extract
//! a slice manually: keep one real component and replace neighbours with
//! non-deterministic stubs that non-det enqueue/dequeue packets.  This mirrors
//! the compositional approach in the existing sDDF Spin models.
//!
//! # UPPAAL Verification
//!
//! Open the generated `.xml` in the UPPAAL GUI or run via `verifyta`:
//!
//! ```text
//! verifyta echo_server.xml
//! ```
//!
//! The embedded query checks global deadlock freedom:
//!
//! ```text
//! A[] not deadlock
//! ```
//!
//! # References
//!
//! - [sDDF signalling protocol docs](https://github.com/au-ts/sddf/blob/main/docs/developing.md#signalling-protocol)
//! - [UPPAAL](https://uppaal.org/)

use std::collections::HashMap;
use std::fmt::Write as FmtWrite;

use anyhow::{Context, Result};

use crate::sdf::SDF;

// ──────────────────────────────────────────────────────────────────────────────
// Internal model types
// ──────────────────────────────────────────────────────────────────────────────

/// Sanitise a PD or channel name for use as a UPPAAL identifier.
fn san(s: &str) -> String {
    s.replace('-', "_")
}

/// Variables generated for one SDF channel A ↔ B.
///
/// Each SDF channel produces two directed rings (A→B and B→A) and the
/// associated notification and want-notify boolean variables.
struct ChanVars {
    /// Sanitised PD name for end_a.
    a: String,
    /// Sanitised PD name for end_b.
    b: String,
}

impl ChanVars {
    /// Ring from A to B (A produces, B consumes).
    fn ring_ab(&self) -> String {
        format!("ring_{}_{}", self.a, self.b)
    }
    /// Ring from B to A (B produces, A consumes).
    fn ring_ba(&self) -> String {
        format!("ring_{}_{}", self.b, self.a)
    }
    /// Notification pending from A to B.
    fn notif_ab(&self) -> String {
        format!("notif_{}_{}", self.a, self.b)
    }
    /// Notification pending from B to A.
    fn notif_ba(&self) -> String {
        format!("notif_{}_{}", self.b, self.a)
    }
    /// B wants A to notify it when ring_AB becomes non-empty.
    fn want_b_from_a(&self) -> String {
        format!("want_{}_from_{}", self.b, self.a)
    }
    /// A wants B to notify it when ring_BA becomes non-empty.
    fn want_a_from_b(&self) -> String {
        format!("want_{}_from_{}", self.a, self.b)
    }
}

/// All per-channel data computed for a single PD.
struct PdConn {
    /// For each channel this PD is connected to:
    /// - `ring_in`: name of the ring that feeds INTO this PD (peers produce here)
    /// - `ring_out`: name of the ring this PD produces INTO
    /// - `notif_in`: boolean variable set when a peer notifies this PD
    /// - `notif_out`: boolean variable this PD sets to notify a peer
    /// - `want_self`: boolean flag this PD sets in Register (want to be notified)
    /// - `want_peer`: boolean flag this PD checks in Notify (peer wants notification)
    channels: Vec<ConnEntry>,
    /// True if this PD has a hardware IRQ (needs `hw_notif_<name>`).
    has_irq: bool,
}

struct ConnEntry {
    ring_in: String,
    ring_out: String,
    notif_in: String,
    notif_out: String,
    want_self: String,
    want_peer: String,
}

// ──────────────────────────────────────────────────────────────────────────────
// Main generator
// ──────────────────────────────────────────────────────────────────────────────

/// Generate a UPPAAL XML model from the SDF IR and write it to `path`.
///
/// The output models every PD as a five-state timed automaton encoding the
/// sDDF three-phase signalling protocol.  Global boolean variables capture
/// ring buffer state and notification/want-notify flags.
pub fn write_uppaal(sdf: &SDF, path: &str) -> Result<()> {
    let xml = build_uppaal_xml(sdf);
    std::fs::write(path, &xml).with_context(|| format!("failed to write UPPAAL file: {path}"))?;
    Ok(())
}

/// Build the complete UPPAAL XML string from the SDF IR.
fn build_uppaal_xml(sdf: &SDF) -> String {
    // ── 1. Build per-channel variable descriptors ──────────────────────────
    let chan_vars: Vec<ChanVars> = sdf
        .channels
        .iter()
        .map(|ch| ChanVars {
            a: san(&ch.end_a.pd),
            b: san(&ch.end_b.pd),
        })
        .collect();

    // ── 2. Build per-PD connection tables ──────────────────────────────────
    // pd_name → PdConn
    let mut pd_conns: HashMap<String, PdConn> = sdf
        .protection_domains
        .iter()
        .map(|pd| {
            (
                san(&pd.name),
                PdConn {
                    channels: Vec::new(),
                    has_irq: pd.irqs.iter().any(|irq| irq.irq > 0),
                },
            )
        })
        .collect();

    for cv in &chan_vars {
        // For end_a (PD A): ring_in is ring_BA, ring_out is ring_AB
        if let Some(conn) = pd_conns.get_mut(&cv.a) {
            conn.channels.push(ConnEntry {
                ring_in: cv.ring_ba(),
                ring_out: cv.ring_ab(),
                notif_in: cv.notif_ba(),
                notif_out: cv.notif_ab(),
                want_self: cv.want_a_from_b(),
                want_peer: cv.want_b_from_a(),
            });
        }
        // For end_b (PD B): ring_in is ring_AB, ring_out is ring_BA
        if let Some(conn) = pd_conns.get_mut(&cv.b) {
            conn.channels.push(ConnEntry {
                ring_in: cv.ring_ab(),
                ring_out: cv.ring_ba(),
                notif_in: cv.notif_ab(),
                notif_out: cv.notif_ba(),
                want_self: cv.want_b_from_a(),
                want_peer: cv.want_a_from_b(),
            });
        }
    }

    // ── 3. Assemble XML ────────────────────────────────────────────────────
    let mut out = String::new();

    write_header(&mut out);
    write_global_decl(&mut out, &chan_vars, &sdf.protection_domains);

    // Template per PD
    for pd in &sdf.protection_domains {
        let name = san(&pd.name);
        let conn = &pd_conns[&name];
        write_pd_template(&mut out, &name, conn);
    }

    // HwStub template (one instance per PD with IRQ)
    let irq_pds: Vec<&str> = sdf
        .protection_domains
        .iter()
        .filter(|pd| !pd.irqs.is_empty())
        .map(|pd| pd.name.as_str())
        .collect();
    if !irq_pds.is_empty() {
        write_hw_stub_template(&mut out);
    }

    write_system_decl(&mut out, &sdf.protection_domains, &irq_pds);
    write_queries(&mut out);

    out.push_str("</nta>\n");
    out
}

// ──────────────────────────────────────────────────────────────────────────────
// XML section writers
// ──────────────────────────────────────────────────────────────────────────────

fn write_header(out: &mut String) {
    out.push_str(concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<!DOCTYPE nta PUBLIC '-//Uppaal Team//DTD Flat System 1.6//EN'",
        " 'http://www.it.uu.se/research/group/darts/uppaal/flat-1_6.dtd'>\n",
        "<nta>\n"
    ));
}

fn write_global_decl(
    out: &mut String,
    chan_vars: &[ChanVars],
    pds: &[crate::sdf::ProtectionDomain],
) {
    out.push_str("  <declaration>\n");
    out.push_str(
        "// sDDF three-phase signalling protocol — global state\n\
         // Generated by fic --emit=uppaal\n\n",
    );

    out.push_str("// Per-channel ring and notification state:\n");
    out.push_str("//   ring_X_Y     — ring from X to Y is non-empty (X produces, Y consumes)\n");
    out.push_str("//   notif_X_Y    — notification from X to Y is pending\n");
    out.push_str("//   want_Y_from_X — Y has registered to be notified by X\n\n");

    for cv in chan_vars {
        // Rings (initially empty = true means empty, so we store "is_empty" as true by default)
        // We invert: ring_X_Y = true means "has items" (non-empty)
        // Actually let's use ring_X_Y_empty naming for clarity
        writeln!(
            out,
            "bool {ring_ab} = false;  // ring {a}→{b}: has items",
            ring_ab = cv.ring_ab(),
            a = cv.a,
            b = cv.b
        )
        .ok();
        writeln!(
            out,
            "bool {ring_ba} = false;  // ring {b}→{a}: has items",
            ring_ba = cv.ring_ba(),
            b = cv.b,
            a = cv.a
        )
        .ok();
        writeln!(
            out,
            "bool {notif_ab} = false;  // notification pending: {a} → {b}",
            notif_ab = cv.notif_ab(),
            a = cv.a,
            b = cv.b
        )
        .ok();
        writeln!(
            out,
            "bool {notif_ba} = false;  // notification pending: {b} → {a}",
            notif_ba = cv.notif_ba(),
            b = cv.b,
            a = cv.a
        )
        .ok();
        writeln!(
            out,
            "bool {want_b} = false;  // {b} wants to be notified by {a}",
            want_b = cv.want_b_from_a(),
            b = cv.b,
            a = cv.a
        )
        .ok();
        writeln!(
            out,
            "bool {want_a} = false;  // {a} wants to be notified by {b}",
            want_a = cv.want_a_from_b(),
            a = cv.a,
            b = cv.b
        )
        .ok();
        out.push('\n');
    }

    // Hardware IRQ booleans for PDs with interrupts
    for pd in pds {
        if !pd.irqs.is_empty() {
            writeln!(
                out,
                "bool hw_notif_{name} = false;  // hardware interrupt pending for {name}",
                name = san(&pd.name)
            )
            .ok();
        }
    }

    out.push_str("  </declaration>\n\n");
}

/// Write the five-state sDDF protocol template for a single PD.
///
/// States:
/// - **Idle** (id0): sleeping; wakes on any incoming notification
/// - **Processing** (id1): drains all input rings, fills all output rings (atomic step)
/// - **Notify** (id2): sends pending notifications to downstream peers
/// - **Register** (id3): sets `want_notify` on all input channels
/// - **DoubleCheck** (id4): verifies all inputs are still empty before sleeping
fn write_pd_template(out: &mut String, name: &str, conn: &PdConn) {
    let tname = format!("T_{name}");

    writeln!(out, "  <template>").ok();
    writeln!(out, "    <name x=\"5\" y=\"5\">{tname}</name>").ok();
    writeln!(out, "    <declaration>// PD: {name}</declaration>").ok();

    // ── Locations ──
    // Layout: Idle(-300,0) Processing(0,0) Notify(300,0)
    //         DoubleCheck(-300,200) Register(0,200)

    out.push_str("    <location id=\"id0\" x=\"-300\" y=\"0\">\n");
    out.push_str("      <name x=\"-340\" y=\"-16\">Idle</name>\n");
    out.push_str("    </location>\n");

    out.push_str("    <location id=\"id1\" x=\"0\" y=\"0\">\n");
    out.push_str("      <name x=\"-40\" y=\"-16\">Processing</name>\n");
    out.push_str("      <urgent/>\n");
    out.push_str("    </location>\n");

    out.push_str("    <location id=\"id2\" x=\"300\" y=\"0\">\n");
    out.push_str("      <name x=\"260\" y=\"-16\">Notify</name>\n");
    out.push_str("    </location>\n");

    out.push_str("    <location id=\"id3\" x=\"0\" y=\"200\">\n");
    out.push_str("      <name x=\"-40\" y=\"184\">Register</name>\n");
    out.push_str("      <urgent/>\n");
    out.push_str("    </location>\n");

    out.push_str("    <location id=\"id4\" x=\"-300\" y=\"200\">\n");
    out.push_str("      <name x=\"-340\" y=\"184\">DoubleCheck</name>\n");
    out.push_str("      <urgent/>\n");
    out.push_str("    </location>\n");

    out.push_str("    <init ref=\"id0\"/>\n");

    // ── Transitions ──

    // ── Idle → Processing (one per input notification + hw IRQ if applicable) ──
    let mut idle_transitions_written = false;

    // Hardware IRQ wake-up
    if conn.has_irq {
        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id0\"/>\n");
        out.push_str("      <target ref=\"id1\"/>\n");
        writeln!(
            out,
            "      <label kind=\"guard\" x=\"-200\" y=\"-30\">hw_notif_{name}</label>"
        )
        .ok();
        writeln!(
            out,
            "      <label kind=\"assignment\" x=\"-200\" y=\"-14\">hw_notif_{name} = false</label>"
        )
        .ok();
        out.push_str("    </transition>\n");
        idle_transitions_written = true;
    }

    // Channel notification wake-ups
    for entry in &conn.channels {
        let notif = &entry.notif_in;
        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id0\"/>\n");
        out.push_str("      <target ref=\"id1\"/>\n");
        writeln!(out, "      <label kind=\"guard\" x=\"-200\" y=\"-30\">{notif}</label>").ok();
        writeln!(
            out,
            "      <label kind=\"assignment\" x=\"-200\" y=\"-14\">{notif} = false</label>"
        )
        .ok();
        out.push_str("    </transition>\n");
        idle_transitions_written = true;
    }

    // If no connections and no IRQ, add a self-loop so the PD doesn't deadlock trivially
    if !idle_transitions_written {
        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id0\"/>\n");
        out.push_str("      <target ref=\"id1\"/>\n");
        out.push_str("    </transition>\n");
    }

    // ── Processing → Notify (atomic step: drain inputs, fill outputs) ──
    {
        // Build the assignment string: set all input rings to false (drained),
        // set all output rings to true (filled, i.e. produced something).
        let mut updates: Vec<String> = Vec::new();
        for entry in &conn.channels {
            updates.push(format!("{} = false", entry.ring_in));
            updates.push(format!("{} = true", entry.ring_out));
        }
        let update_str = updates.join(", ");

        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id1\"/>\n");
        out.push_str("      <target ref=\"id2\"/>\n");
        if !update_str.is_empty() {
            writeln!(
                out,
                "      <label kind=\"assignment\" x=\"50\" y=\"-14\">{update_str}</label>"
            )
            .ok();
        }
        out.push_str("    </transition>\n");
    }

    // ── Notify → Notify self-loops (one per output channel needing notification) ──
    for entry in &conn.channels {
        let want = &entry.want_peer;
        let notif_out = &entry.notif_out;
        let ring_out = &entry.ring_out;
        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id2\"/>\n");
        out.push_str("      <target ref=\"id2\"/>\n");
        // Guard: peer wants notification AND we have output for them
        writeln!(
            out,
            "      <label kind=\"guard\" x=\"340\" y=\"-16\">{want} &amp;&amp; {ring_out}</label>"
        )
        .ok();
        writeln!(
            out,
            "      <label kind=\"assignment\" x=\"340\" y=\"0\">{notif_out} = true, {want} = false</label>"
        )
        .ok();
        out.push_str("    </transition>\n");
    }

    // ── Notify → Register (when no peers need notification) ──
    {
        let no_notify_guard = if conn.channels.is_empty() {
            String::new()
        } else {
            conn.channels
                .iter()
                .map(|e| format!("!{} || !{}", e.want_peer, e.ring_out))
                .collect::<Vec<_>>()
                .join(" &amp;&amp;\n               ")
        };

        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id2\"/>\n");
        out.push_str("      <target ref=\"id3\"/>\n");
        if !no_notify_guard.is_empty() {
            writeln!(
                out,
                "      <label kind=\"guard\" x=\"160\" y=\"80\">{no_notify_guard}</label>"
            )
            .ok();
        }
        out.push_str("    </transition>\n");
    }

    // ── Register → DoubleCheck (set all want_notify_self flags) ──
    {
        let mut updates: Vec<String> = Vec::new();
        for entry in &conn.channels {
            updates.push(format!("{} = true", entry.want_self));
        }
        let update_str = updates.join(", ");

        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id3\"/>\n");
        out.push_str("      <target ref=\"id4\"/>\n");
        if !update_str.is_empty() {
            writeln!(
                out,
                "      <label kind=\"assignment\" x=\"-200\" y=\"216\">{update_str}</label>"
            )
            .ok();
        }
        out.push_str("    </transition>\n");
    }

    // ── DoubleCheck → Idle (all inputs still empty) ──
    {
        let guard = if conn.channels.is_empty() {
            "true".to_string()
        } else {
            conn.channels
                .iter()
                .map(|e| format!("!{}", e.ring_in))
                .collect::<Vec<_>>()
                .join(" &amp;&amp; ")
        };

        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id4\"/>\n");
        out.push_str("      <target ref=\"id0\"/>\n");
        writeln!(
            out,
            "      <label kind=\"guard\" x=\"-350\" y=\"80\">{guard}</label>"
        )
        .ok();
        out.push_str("    </transition>\n");
    }

    // ── DoubleCheck → Processing (some input became non-empty during registration) ──
    {
        let guard = if conn.channels.is_empty() {
            "false".to_string()
        } else {
            conn.channels
                .iter()
                .map(|e| e.ring_in.as_str())
                .collect::<Vec<_>>()
                .join(" || ")
        };

        // Also clear the want_self flags we just set (we're going to process directly)
        let mut updates: Vec<String> = Vec::new();
        for entry in &conn.channels {
            updates.push(format!("{} = false", entry.want_self));
        }
        let update_str = updates.join(", ");

        out.push_str("    <transition>\n");
        out.push_str("      <source ref=\"id4\"/>\n");
        out.push_str("      <target ref=\"id1\"/>\n");
        writeln!(
            out,
            "      <label kind=\"guard\" x=\"-150\" y=\"80\">{guard}</label>"
        )
        .ok();
        if !update_str.is_empty() {
            writeln!(
                out,
                "      <label kind=\"assignment\" x=\"-150\" y=\"96\">{update_str}</label>"
            )
            .ok();
        }
        out.push_str("    </transition>\n");
    }

    out.push_str("  </template>\n\n");
}

/// Write the hardware stub template (non-deterministically fires IRQ).
///
/// The HwStub can always non-deterministically set `hw_notif_<pd>` to true,
/// modelling a hardware interrupt arriving at any time.  The stub's `Firing`
/// location is urgent so the notification is delivered immediately.
fn write_hw_stub_template(out: &mut String) {
    out.push_str("  <template>\n");
    out.push_str("    <name x=\"5\" y=\"5\">HwStub</name>\n");
    out.push_str("    <parameter>bool &amp;hw_notif</parameter>\n");
    out.push_str("    <declaration>// Non-deterministic hardware interrupt stub</declaration>\n");

    out.push_str("    <location id=\"id0\" x=\"0\" y=\"0\">\n");
    out.push_str("      <name x=\"-30\" y=\"-16\">Idle</name>\n");
    out.push_str("    </location>\n");

    out.push_str("    <location id=\"id1\" x=\"200\" y=\"0\">\n");
    out.push_str("      <name x=\"170\" y=\"-16\">Firing</name>\n");
    out.push_str("      <urgent/>\n");
    out.push_str("    </location>\n");

    out.push_str("    <init ref=\"id0\"/>\n");

    // Idle → Firing (non-det: can always fire)
    out.push_str("    <transition>\n");
    out.push_str("      <source ref=\"id0\"/>\n");
    out.push_str("      <target ref=\"id1\"/>\n");
    out.push_str("    </transition>\n");

    // Firing → Idle (deliver IRQ, can only happen when hw_notif is not already set)
    out.push_str("    <transition>\n");
    out.push_str("      <source ref=\"id1\"/>\n");
    out.push_str("      <target ref=\"id0\"/>\n");
    out.push_str("      <label kind=\"guard\" x=\"50\" y=\"20\">!hw_notif</label>\n");
    out.push_str("      <label kind=\"assignment\" x=\"50\" y=\"36\">hw_notif = true</label>\n");
    out.push_str("    </transition>\n");

    out.push_str("  </template>\n\n");
}

fn write_system_decl(
    out: &mut String,
    pds: &[crate::sdf::ProtectionDomain],
    irq_pds: &[&str],
) {
    out.push_str("  <system>\n");
    out.push_str("// Instantiate one automaton per protection domain\n");

    for pd in pds {
        let name = san(&pd.name);
        writeln!(out, "{name} = T_{name}();").ok();
    }

    // Instantiate HwStub for each PD with IRQs
    for &pd_name in irq_pds {
        let name = san(pd_name);
        writeln!(out, "hw_stub_{name} = HwStub(hw_notif_{name});").ok();
    }

    out.push_str("\nsystem ");
    let mut parts: Vec<String> = pds.iter().map(|pd| san(&pd.name)).collect();
    for &pd_name in irq_pds {
        parts.push(format!("hw_stub_{}", san(pd_name)));
    }
    out.push_str(&parts.join(", "));
    out.push_str(";\n");

    out.push_str("  </system>\n\n");
}

fn write_queries(out: &mut String) {
    out.push_str("  <queries>\n");
    out.push_str("    <query>\n");
    out.push_str("      <formula>A[] not deadlock</formula>\n");
    out.push_str("      <comment>Global deadlock freedom: the sDDF signalling protocol must ensure\n");
    out.push_str("no state is reachable where all components are blocked waiting for a\n");
    out.push_str("notification that will never arrive.</comment>\n");
    out.push_str("    </query>\n");
    out.push_str("    <query>\n");
    out.push_str("      <formula>E&lt;&gt; deadlock</formula>\n");
    out.push_str("      <comment>Witness: if this query is satisfiable the protocol has a bug.\n");
    out.push_str("Expected result: NOT satisfiable (deadlock is unreachable).</comment>\n");
    out.push_str("    </query>\n");
    out.push_str("  </queries>\n");
}

// ──────────────────────────────────────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdf::{Channel, ChannelEnd, ProtectionDomain, SDF};

    fn make_sdf() -> SDF {
        let mut sdf = SDF::new();
        sdf.protection_domains
            .push(ProtectionDomain::new("pd_a".into(), 100, "pd_a.elf".into(), 1000, 1000));
        sdf.protection_domains
            .push(ProtectionDomain::new("pd_b".into(), 200, "pd_b.elf".into(), 1000, 1000));
        sdf.channels.push(Channel {
            end_a: ChannelEnd {
                pd: "pd_a".into(),
                id: 0,
                pp: false,
            },
            end_b: ChannelEnd {
                pd: "pd_b".into(),
                id: 0,
                pp: false,
            },
        });
        sdf
    }

    #[test]
    fn test_uppaal_xml_structure() {
        let sdf = make_sdf();
        let xml = build_uppaal_xml(&sdf);
        assert!(xml.contains("<nta>"), "missing <nta>");
        assert!(xml.contains("</nta>"), "missing </nta>");
        assert!(xml.contains("<declaration>"), "missing global declaration");
        assert!(xml.contains("<template>"), "missing template");
        assert!(xml.contains("<system>"), "missing system block");
        assert!(xml.contains("<queries>"), "missing queries");
        assert!(xml.contains("A[] not deadlock"), "missing deadlock query");
    }

    #[test]
    fn test_uppaal_xml_contains_pd_templates() {
        let sdf = make_sdf();
        let xml = build_uppaal_xml(&sdf);
        assert!(xml.contains("T_pd_a"), "missing pd_a template");
        assert!(xml.contains("T_pd_b"), "missing pd_b template");
    }

    #[test]
    fn test_uppaal_xml_contains_channel_vars() {
        let sdf = make_sdf();
        let xml = build_uppaal_xml(&sdf);
        // Ring and notification variables for the single channel
        assert!(xml.contains("ring_pd_a_pd_b"), "missing ring A→B");
        assert!(xml.contains("ring_pd_b_pd_a"), "missing ring B→A");
        assert!(xml.contains("notif_pd_a_pd_b"), "missing notif A→B");
        assert!(xml.contains("want_pd_b_from_pd_a"), "missing want flag");
    }

    #[test]
    fn test_uppaal_xml_states() {
        let sdf = make_sdf();
        let xml = build_uppaal_xml(&sdf);
        assert!(xml.contains("Idle"), "missing Idle state");
        assert!(xml.contains("Processing"), "missing Processing state");
        assert!(xml.contains("Notify"), "missing Notify state");
        assert!(xml.contains("Register"), "missing Register state");
        assert!(xml.contains("DoubleCheck"), "missing DoubleCheck state");
    }

    #[test]
    fn test_write_uppaal_to_file() {
        let sdf = make_sdf();
        let tmp = std::env::temp_dir().join("uppaal_test.xml");
        write_uppaal(&sdf, tmp.to_str().unwrap()).expect("write_uppaal failed");
        assert!(tmp.exists());
        let content = std::fs::read_to_string(&tmp).unwrap();
        assert!(content.contains("<nta>"));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_uppaal_irq_pd_gets_hw_stub() {
        let mut sdf = SDF::new();
        let mut pd = ProtectionDomain::new("drv".into(), 200, "drv.elf".into(), 1000, 1000);
        pd.irqs.push(crate::sdf::Irq {
            irq: 79,
            id: 0,
            trigger: crate::sdf::IrqTrigger::Level,
        });
        sdf.protection_domains.push(pd);
        let xml = build_uppaal_xml(&sdf);
        assert!(xml.contains("HwStub"), "missing HwStub template");
        assert!(xml.contains("hw_notif_drv"), "missing hw IRQ variable");
        assert!(xml.contains("hw_stub_drv"), "missing hw stub instance");
    }
}
