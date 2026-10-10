//! Graphviz DOT graph generation for Fiducia system topology.
//!
//! Generates a `.dot` file from the resolved AST showing:
//! - Protection domains as virtual address-space columns (HTML label tables)
//! - Memory regions as plain rectangles
//! - Channel connections between PDs (solid directed edges)
//! - Memory mappings anchored from each vaddr row in the PD to its region (dashed edges)
//!
//! Render with: `dot -Tpng output.dot -o output.png`

use std::collections::HashMap;
use std::fmt::Write as FmtWrite;

use anyhow::{Context, Result};

use crate::ast::ChannelKind;
use crate::rast::Rast;

/// One row per mapped region in a PD's address-space table: explicit
/// `Mapping`s plus channel-buffer regions (implicitly mapped into both
/// endpoints, #239).
struct Row<'a> {
    region: &'a str,
    vaddr: Option<u64>,
    perms: &'a str,
}

/// Write a Graphviz DOT representation of `rast` to `path`.
pub fn write_dot(rast: &Rast, path: &str) -> Result<()> {
    let out = render(rast)?;
    std::fs::write(path, out).with_context(|| format!("failed to write DOT file: {path}"))
}

/// Render the Graphviz DOT representation of `rast` as a string.
///
/// Pure: no I/O. `write_dot` is this plus one `fs::write`; the benchmark
/// times this function so file-system noise stays out of its samples (#358).
#[allow(clippy::too_many_lines)]
pub fn render(rast: &Rast) -> Result<String> {
    let mut out = String::new();
    let pd_name = |pd| rast.pds[pd].name.as_str();

    let mut pd_rows: HashMap<&str, Vec<Row>> = HashMap::new();
    for prog in rast.programs.iter() {
        let rows = pd_rows.entry(pd_name(prog.pd)).or_default();
        for m in prog.mappings.iter() {
            rows.push(Row {
                region: rast.mrs[m.region].name.as_str(),
                vaddr: Some(m.vaddr),
                perms: m.perms.as_str(),
            });
        }
    }
    for ch in rast.chans.iter() {
        let Some(buffer) = &ch.buffer else { continue };
        let region = rast.mrs[buffer.region].name.as_str();
        for end in [ch.sender, ch.receiver] {
            let rows = pd_rows.entry(pd_name(end.pd)).or_default();
            if rows.iter().any(|r| r.region == region) {
                continue; // self-loop channel: one row is enough
            }
            rows.push(Row {
                region,
                vaddr: end.vaddr,
                perms: "rw",
            });
        }
    }

    // Build a map of mr_name -> size (bytes) for vaddr range display
    let mr_sizes: HashMap<&str, u64> = rast
        .mrs
        .iter()
        .map(|mr| (mr.name.as_str(), mr.size.value()))
        .collect();

    writeln!(out, "digraph fiducia {{")?;
    writeln!(out, "    rankdir=LR;")?;
    writeln!(
        out,
        "    graph [fontname=\"Helvetica\", splines=line, ranksep=1.5, nodesep=0.6];"
    )?;
    writeln!(out, "    node  [fontname=\"Helvetica\", fontsize=11];")?;
    writeln!(out, "    edge  [fontname=\"Helvetica\", fontsize=9];")?;
    writeln!(out)?;

    // PD names for rank alignment, in declaration order.
    let pd_names: Vec<&str> = rast.pds.iter().map(|pd| pd.name.as_str()).collect();

    // Protection domain nodes — HTML table showing virtual address space layout
    writeln!(out, "    // Protection Domains (virtual address space)")?;
    for pd in rast.pds.iter() {
        // Sort rows descending by vaddr (highest at top, like a memory diagram)
        let mut sorted: Vec<&Row> = pd_rows
            .get(pd.name.as_str())
            .map(|rows| rows.iter().collect())
            .unwrap_or_default();
        sorted.sort_by_key(|r| std::cmp::Reverse(r.vaddr));

        writeln!(out, "    // PD: {}", pd.name)?;
        write!(
            out,
            "    {:?} [shape=plain, label=<\
                 <TABLE BORDER=\"0\" CELLBORDER=\"0\" CELLSPACING=\"0\" CELLPADDING=\"0\">",
            pd.name
        )?;

        // Header row (spans both columns)
        write!(
            out,
            "<TR><TD COLSPAN=\"2\" BGCOLOR=\"#4a90d9\" ALIGN=\"CENTER\" CELLPADDING=\"4\">\
                 <FONT COLOR=\"white\"><B>{}</B>  pri={}</FONT></TD></TR>",
            pd.name, pd.priority
        )?;

        // Memory-map style: boundary rows interleaved with content rows.
        // Left col = address label; right col = region box.
        // Layout per region (sorted high→low):
        //   boundary row  (end vaddr)
        //   content  row  (region name + perms, PORT here)
        // followed by one final boundary row (start vaddr of lowest region).
        for (i, row) in sorted.iter().enumerate() {
            let bgcolor = if i % 2 == 0 { "#eaf4fb" } else { "#d0e8f5" };
            let port = mapping_port(&pd.name, row.region);
            let mr_size = mr_sizes.get(row.region).copied().unwrap_or(0);

            // Boundary line: address = vaddr + size (top of this region)
            let top_addr = row.vaddr.map(|v| format!("{:#x}", v + mr_size));
            let top_label = top_addr.as_deref().unwrap_or("");
            write!(
                out,
                "<TR>\
                     <TD ALIGN=\"RIGHT\" VALIGN=\"BOTTOM\" CELLPADDING=\"1\">\
                     <FONT COLOR=\"#555555\" POINT-SIZE=\"8\">{top_label}</FONT></TD>\
                     <TD BORDER=\"1\" SIDES=\"T\" WIDTH=\"120\" CELLPADDING=\"0\"></TD>\
                     </TR>"
            )?;

            // Content row: region name inside the coloured box
            write!(
                out,
                "<TR>\
                     <TD WIDTH=\"60\"></TD>\
                     <TD PORT=\"{port}\" BGCOLOR=\"{bgcolor}\" ALIGN=\"LEFT\" CELLPADDING=\"4\">\
                     <B>{}</B></TD>\
                     </TR>",
                row.region,
            )?;
        }

        // Final boundary row: vaddr of the lowest mapping
        if let Some(last) = sorted.last() {
            let bottom = last.vaddr.map(|v| format!("{v:#x}"));
            let bottom_label = bottom.as_deref().unwrap_or("");
            write!(
                out,
                "<TR>\
                     <TD ALIGN=\"RIGHT\" VALIGN=\"TOP\" CELLPADDING=\"1\">\
                     <FONT COLOR=\"#555555\" POINT-SIZE=\"8\">{bottom_label}</FONT></TD>\
                     <TD BORDER=\"1\" SIDES=\"T\" CELLPADDING=\"0\"></TD>\
                     </TR>"
            )?;
        }

        writeln!(out, "</TABLE>>];")?;
    }

    // Keep all PDs in the same rank (one vertical column on the left).
    // constraint=false on channel edges (below) stops those edges from
    // interfering with this rank assignment.
    if !pd_names.is_empty() {
        let names_str = pd_names
            .iter()
            .map(|n| format!("{n:?}"))
            .collect::<Vec<_>>()
            .join("; ");
        writeln!(out, "    {{ rank=same; {names_str}; }}")?;
    }
    writeln!(out)?;

    // Memory region nodes — grouped in a cluster so they form one vertical column
    writeln!(out, "    // Memory Regions (physical memory column)")?;
    writeln!(out, "    subgraph cluster_memory {{")?;
    writeln!(
        out,
        "        label=\"Physical Memory\"; style=filled; fillcolor=\"#f9f9f9\";\
         \n        color=\"#aaaaaa\"; fontname=\"Helvetica\"; fontsize=12;"
    )?;

    for mr in rast.mrs.iter() {
        let size_str = fmt_bytes(mr.size.value());
        let phys = mr
            .phys_addr
            .map_or(String::new(), |a| format!("<BR/>@ {a:#x}"));
        writeln!(
            out,
            "        {:?} [shape=box, style=filled, fillcolor=\"#fffacd\", \
             label=<\
             <TABLE BORDER=\"0\" CELLBORDER=\"0\" CELLSPACING=\"2\">\
             <TR><TD><B>{}</B></TD></TR>\
             <TR><TD>{}{}</TD></TR>\
             <TR><TD><FONT COLOR=\"#888888\">[{}]</FONT></TD></TR>\
             </TABLE>>];",
            mr.name, mr.name, size_str, phys, mr.security_label,
        )?;
    }

    writeln!(out, "    }}")?;
    writeln!(out)?;

    // Channel edges — solid, between PD nodes, direction from ChannelKind
    writeln!(out, "    // Channels")?;
    for ch in rast.chans.iter() {
        let (dir, suffix) = match ch.kind {
            ChannelKind::AsyncBi => ("both", ""),
            ChannelKind::AsyncUni => ("forward", ""),
            ChannelKind::SyncUni => ("forward", " [pp]"),
        };
        writeln!(
            out,
            "    {:?} -> {:?} [xlabel=\"{}{}\", style=solid, dir={dir}, \
             color=\"#333333\", penwidth=1.5, constraint=false];",
            pd_name(ch.sender.pd),
            pd_name(ch.receiver.pd),
            ch.name,
            suffix,
        )?;
    }
    writeln!(out)?;

    // Mapping edges — dashed, anchored from the specific port row in the PD
    // table. Covers explicit mappings and channel-buffer regions alike.
    writeln!(out, "    // Mappings")?;
    for pd in &pd_names {
        let Some(rows) = pd_rows.get(pd) else {
            continue;
        };
        for row in rows {
            let port = mapping_port(pd, row.region);
            writeln!(
                out,
                "    {pd:?}:{port} -> {:?} [style=dashed, color=\"#888888\", arrowsize=0.7, \
                 xlabel=\"{}\", fontcolor=\"#666666\", fontsize=9];",
                row.region, row.perms,
            )?;
        }
    }

    writeln!(out, "}}")?;

    Ok(out)
}

/// Generate a stable DOT port name for a PD's mapping to a memory region.
fn mapping_port(pd_name: &str, mr_name: &str) -> String {
    format!(
        "m_{}_{}",
        pd_name.replace('-', "_"),
        mr_name.replace('-', "_")
    )
}

#[allow(clippy::cast_precision_loss)]
fn fmt_bytes(n: u64) -> String {
    if n >= 1_048_576 {
        format!("{:.1} MB", n as f64 / 1_048_576.0)
    } else if n >= 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{n} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::tree::built;

    fn dot(fis: &str) -> String {
        let (rast, _) = built(fis, &[]).expect("builds");
        let path = std::env::temp_dir().join(format!("fic_dot_test_{}.dot", fis.len()));
        let path_str = path.to_str().unwrap();
        write_dot(&rast, path_str).unwrap();
        let out = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        out
    }

    #[test]
    fn write_dot_renders_pds_and_channel_edges() {
        let out = dot("ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan ch1 = a <-> b;");
        assert!(out.contains("\"a\""));
        assert!(out.contains("\"b\""));
        assert!(out.contains("\"a\" -> \"b\" [xlabel=\"ch1\""));
    }

    #[test]
    fn buffer_region_rows_and_edges_in_both_endpoints() {
        let out = dot("MemoryRegion ring(0x1000);\n\
             ProtectionDomain a(10);\n\
             ProtectionDomain b(20);\n\
             Chan c = a --> b via ring;");
        // Both endpoints show the buffer region in their address space and
        // a dashed mapping edge to it.
        assert!(out.contains("\"a\":m_a_ring -> \"ring\""));
        assert!(out.contains("\"b\":m_b_ring -> \"ring\""));
    }
}
