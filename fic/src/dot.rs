//! Graphviz DOT graph generation for Fiducia system topology.
//!
//! Generates a `.dot` file from a compiled [`Fiducia`] AST showing:
//! - Protection domains (solid rectangles)
//! - Memory regions (ellipses)
//! - Channels between PDs (solid directed edges)
//! - Memory mappings from PDs to regions (dashed edges)
//!
//! Render with: `dot -Tpng output.dot -o output.png`

use std::fmt::Write as FmtWrite;

use anyhow::{Context, Result};

use crate::parser::ast::{ChannelKind, Declaration, Fiducia};

/// Write a Graphviz DOT representation of `fiducia` to `path`.
pub fn write_dot(fiducia: &Fiducia, path: &str) -> Result<()> {
    let mut out = String::new();

    writeln!(out, "digraph fiducia {{")?;
    writeln!(out, "    rankdir=LR;")?;
    writeln!(out, "    node [fontname=\"Helvetica\"];")?;
    writeln!(out)?;

    // Protection domain nodes
    writeln!(out, "    // Protection Domains")?;
    for decl in &fiducia.system.declarations {
        if let Declaration::ProtectionDomain(pd) = decl {
            writeln!(
                out,
                "    {:?} [shape=box, style=filled, fillcolor=\"#d0e8ff\", \
                 label=\"{}\npri={}\"];",
                pd.name, pd.name, pd.priority,
            )?;
        }
    }
    writeln!(out)?;

    // Memory region nodes
    writeln!(out, "    // Memory Regions")?;
    for decl in &fiducia.system.declarations {
        if let Declaration::MemoryRegion(mr) = decl {
            let size_str = fmt_bytes(mr.size.value());
            let phys = mr
                .phys_addr
                .map_or(String::new(), |a| format!("\n@ {a:#x}"));
            writeln!(
                out,
                "    {:?} [shape=ellipse, style=filled, fillcolor=\"#fffacd\", \
                 label=\"{}\n{}{}\n[{}]\"];",
                mr.name, mr.name, size_str, phys, mr.security_label,
            )?;
        }
    }
    writeln!(out)?;

    // Channel edges
    writeln!(out, "    // Channels")?;
    for decl in &fiducia.system.declarations {
        if let Declaration::Channel(ch) = decl {
            let (dir, suffix) = match ch.kind {
                ChannelKind::AsyncBi => ("both", ""),
                ChannelKind::AsyncUni => ("forward", ""),
                ChannelKind::SyncUni => ("forward", " [pp]"),
            };
            writeln!(
                out,
                "    {:?} -> {:?} [label=\"{}{}\", style=solid, dir={dir}];",
                ch.pd_a, ch.pd_b, ch.name, suffix,
            )?;
        }
    }
    writeln!(out)?;

    // Mapping edges (dashed)
    writeln!(out, "    // Mappings")?;
    for prog in &fiducia.programs {
        for mapping in &prog.program.mappings {
            let vaddr_str = mapping
                .vaddr
                .map_or(String::new(), |a| format!("\n{a:#x}"));
            writeln!(
                out,
                "    {:?} -> {:?} [style=dashed, label=\"{}{}\"];",
                prog.pd_name,
                mapping.mem_region,
                mapping.perms.as_str(),
                vaddr_str,
            )?;
        }
    }

    writeln!(out, "}}")?;

    std::fs::write(path, &out).with_context(|| format!("failed to write DOT file: {path}"))?;
    Ok(())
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
