//! Fiducia AST → UPPAAL NTA lowering.
//!
//! Two passes:
//! 1. Collect channels and emit global declarations.
//! 2. Walk each PD's `Process:` declarations into a template subgraph.
//!
//! Translation scheme summary (see #102 for the full table):
//! - Bidirectional unbuffered `Chan` → native UPPAAL `chan c;`
//! - Buffered `Async Chan via N` → `int[0,N] c_buf;` counter
//! - Each PD → one `Template`
//! - Computation events → template-local UPPAAL functions; edges that
//!   prefix on the event carry update label `ev();`
//! - Process algebra (`Skip` / `Div` / `Prefix` / `Seq` / `Choice` /
//!   `Guard` / `ProcessRef`) → location/transition graph

use crate::parser::{ChannelDecl, Declaration, Fiducia, ProtectionDomainDecl};

use super::ir::{Location, Nta, Template};

/// Lower a validated Fiducia project to a UPPAAL NTA.
pub fn lower(fiducia: &Fiducia) -> Nta {
    let mut nta = Nta::default();

    // Pass 1: channels → global declarations.
    for decl in &fiducia.system.declarations {
        if let Declaration::Channel(ch) = decl {
            lower_channel(&mut nta, ch);
        }
    }

    // Pass 2: PDs → templates (skeletons; the per-PD Process: bodies
    // are filled in by subsequent commits).
    for decl in &fiducia.system.declarations {
        if let Declaration::ProtectionDomain(pd) = decl {
            lower_pd_skeleton(&mut nta, pd);
        }
    }

    nta
}

/// Add the global declaration line(s) for one Fiducia channel.
fn lower_channel(nta: &mut Nta, ch: &ChannelDecl) {
    match &ch.buffer {
        None => {
            // Unbuffered channel — pure rendezvous in UPPAAL.
            nta.global_declarations.push(format!("chan {};", ch.name));
        }
        Some(_) => {
            // Buffered channels (Async ... via N) need a counter
            // encoding. The capacity is not yet surfaced through the
            // AST in a form usable here; defer until the first demo
            // exercises this path. Until then, leave a placeholder
            // comment so the omission is visible in the generated XML.
            nta.global_declarations.push(format!(
                "// TODO: buffered chan `{}` not yet translated",
                ch.name
            ));
        }
    }
}

/// Add a template skeleton (single initial location, no transitions
/// yet) for one Fiducia `ProtectionDomain` plus the `<system>` lines
/// that instantiate it.
fn lower_pd_skeleton(nta: &mut Nta, pd: &ProtectionDomainDecl) {
    let template_name = upper_camel(&pd.name);
    let init_id = format!("{}_init", pd.name);

    nta.templates.push(Template {
        name: template_name.clone(),
        declarations: Vec::new(),
        locations: vec![Location {
            id: init_id.clone(),
            name: "Init".to_string(),
        }],
        init: init_id,
        transitions: Vec::new(),
    });
    nta.instances
        .push(format!("{} = {}();", pd.name, template_name));
    nta.system_processes.push(pd.name.clone());
}

/// Map a `snake_case` identifier to `UpperCamelCase` for a UPPAAL
/// template name (e.g. `eth_outer` → `EthOuter`, `phil0` → `Phil0`).
fn upper_camel(snake: &str) -> String {
    let mut out = String::with_capacity(snake.len());
    for segment in snake.split('_') {
        let mut chars = segment.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::upper_camel;

    #[test]
    fn upper_camel_single_segment() {
        assert_eq!(upper_camel("phil0"), "Phil0");
    }

    #[test]
    fn upper_camel_multi_segment() {
        assert_eq!(upper_camel("eth_outer"), "EthOuter");
        assert_eq!(upper_camel("eth_outer_foo"), "EthOuterFoo");
    }

    #[test]
    fn upper_camel_empty() {
        assert_eq!(upper_camel(""), "");
    }
}
