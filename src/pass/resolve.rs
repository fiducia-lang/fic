//! Name resolution pass — checks that every identifier reference names
//! something declared, and that declarations within a scope are unambiguous.
//!
//! This pass runs after parsing and before layout/typecheck. It is the single
//! home for name-resolution concerns; `pass::layout` then computes values
//! (ids, vaddrs) for the names resolved here, assuming references are valid.
//!
//! # Checks performed
//!
//! - **Channel PD references**: both a channel's `sender` and `receiver`
//!   must name a declared `ProtectionDomain`.
//! - **System composition PD references**: every PD named in a `System = ...`
//!   composition must be declared.
//! - **Mapping memory region references**: a mapping's `memRegion` must name
//!   a declared `MemoryRegion`.
//! - **Duplicate mapping names** within a PD. Mapping names also derive the
//!   auto-emitted setvar symbols (`<mapping>_vaddr` etc.), so uniqueness here
//!   guarantees setvar symbol uniqueness too.
//!
//! # Future checks (TODO)
//!
//! - Duplicate channel endpoint IDs within a PD (once explicit channel IDs are
//!   supported in `.fi` syntax).

use std::collections::{HashMap, HashSet};

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::{PdProgram, System};

/// Run the name resolution pass over a system description and its PD programs.
///
/// Returns `Err` if any reference is undeclared or any clash is detected;
/// the diagnostics point back to the offending source locations.
pub fn resolve(system: &System, programs: &[PdProgram]) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();

    let pd_names: HashSet<&str> = system
        .protection_domains
        .iter()
        .map(|pd| pd.name.as_str())
        .collect();
    let mr_names: HashSet<&str> = system
        .memory_regions
        .iter()
        .map(|mr| mr.name.as_str())
        .collect();

    resolve_channel_refs(system, &pd_names, &mut errors);
    resolve_system_refs(system, &pd_names, &mut errors);

    for pd in programs {
        resolve_pd(pd, &mr_names, &mut errors);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

/// Check that every channel's sender/receiver names a declared PD.
fn resolve_channel_refs(system: &System, pd_names: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    for ch in &system.channels {
        if !pd_names.contains(ch.sender.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': protection domain '{}' is not declared",
                    ch.name, ch.sender
                ),
                ch.sender_offset..ch.sender_offset + ch.sender.len(),
                system.filename.clone(),
            ));
        }
        if !pd_names.contains(ch.receiver.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': protection domain '{}' is not declared",
                    ch.name, ch.receiver
                ),
                ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
                system.filename.clone(),
            ));
        }
    }
}

/// Check that every PD named in a `System = ...` composition is declared.
fn resolve_system_refs(system: &System, pd_names: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    if let Some(sys) = &system.system {
        for (name, offset) in &sys.pds {
            if !pd_names.contains(name.as_str()) {
                errors.push(Diagnostic::at(
                    format!("system composition: protection domain '{name}' is not declared"),
                    *offset..*offset + name.len(),
                    system.filename.clone(),
                ));
            }
        }
    }
}

/// Resolve names within a single PD program.
fn resolve_pd(pd: &PdProgram, mr_names: &HashSet<&str>, errors: &mut Vec<Diagnostic>) {
    let program = &pd.program;
    let src = &program.filename;

    // ── Mapping memory region references ─────────────────────────────────────
    for mapping in &program.mappings {
        if !mr_names.contains(mapping.mem_region.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "mapping '{}' in PD '{}': memory region '{}' is not declared",
                    mapping.name, pd.pd_name, mapping.mem_region
                ),
                mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
                src.clone(),
            ));
        }
    }

    // ── Duplicate mapping names ──────────────────────────────────────────────
    let mut seen_mappings: HashMap<&str, usize> = HashMap::new();
    for mapping in &program.mappings {
        if let Some(&prev_offset) = seen_mappings.get(mapping.name.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "PD '{}': mapping '{}' declared more than once (first at offset {prev_offset})",
                    pd.pd_name, mapping.name
                ),
                mapping.span.clone(),
                src.clone(),
            ));
        } else {
            seen_mappings.insert(mapping.name.as_str(), mapping.span.start);
        }
    }

    // TODO: Duplicate channel endpoint IDs within a PD.
    //       Once `.fi` syntax supports explicit channel IDs (e.g. `Chan foo id=3;`),
    //       collect them here and reject duplicates before validation enforces the
    //       ≤ 63 upper bound.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{ast::PdProgram, parse_program, parse_system};

    fn sys(src: &str) -> System {
        let mut system = parse_system(src).unwrap();
        system.filename = "test.fis".into();
        system
    }

    fn pd(src: &str, name: &str) -> PdProgram {
        let mut prog = parse_program(src).unwrap();
        prog.filename = "test.fi".into();
        PdProgram {
            pd_name: name.into(),
            program: prog,
        }
    }

    #[test]
    fn test_no_clashes() {
        let system = sys("MemoryRegion mr(0x1000);");
        let pds = [pd(
            r#"
import "eth.c" as eth;
Mapping reg(mr, 0x1000, "rw");
"#,
            "pd1",
        )];
        assert!(resolve(&system, &pds).is_ok());
    }

    #[test]
    fn test_duplicate_mapping_name() {
        let system = sys("MemoryRegion mr1(0x1000);\nMemoryRegion mr2(0x2000);");
        let pds = [pd(
            r#"
Mapping buf(mr1, 0x1000, "rw");
Mapping buf(mr2, 0x2000, "rw");
"#,
            "pd1",
        )];
        let err = resolve(&system, &pds).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("declared more than once"));
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let system = sys("ProtectionDomain pd1(100);\nChan ch = pd1 <-> missing;");
        let err = resolve(&system, &[]).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("missing"));
        assert!(err.0[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let system = sys("ProtectionDomain pd1(100);\nSystem = pd1 ||| ghost;");
        let err = resolve(&system, &[]).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let system = sys("ProtectionDomain pd1(100);");
        let pds = [pd(r#"Mapping m(nonexistent, "rw");"#, "pd1")];
        let err = resolve(&system, &pds).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("nonexistent"));
    }
}
