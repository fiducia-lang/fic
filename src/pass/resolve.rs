//! Name resolution pass — the *define* phase: checks that every identifier
//! reference names something declared in the [`SymbolTable`].
//!
//! Runs after [`pass::symtab::build`](crate::pass::symtab::build) (the
//! *declare* phase, which owns every duplicate-name diagnostic) and before
//! materialize/typecheck. It reads the table and reports; it builds no
//! table of its own.
//!
//! # Checks performed
//!
//! - **Channel PD references**: both a channel's `sender` and `receiver`
//!   must name a declared `ProtectionDomain`.
//! - **System composition PD references**: every PD named in a `System = ...`
//!   composition must be declared.
//! - **Channel buffer references**: a channel's `via buf` region must name a
//!   declared `MemoryRegion`.
//! - **Mapping memory region references**: a mapping's `memRegion` must name
//!   a declared `MemoryRegion`.
//! - **Memory region exclusivity**: a region backing a channel buffer may
//!   only be used by that channel, never by an explicit `Mapping`.
//!
//! # Future checks (TODO)
//!
//! - Duplicate channel endpoint IDs within a PD (once explicit channel IDs are
//!   supported in `.fi` syntax).
//! - A non-buffer MR mapped by more than one PD should be rejected — plain
//!   shared memory belongs behind a channel buffer instead. The diode
//!   fixture's buffers were converted in #239; whether device MRs
//!   (`phys_addr` set) should be exempt from this check entirely (hardware
//!   sharing may need its own exemption rather than going through a
//!   channel at all) is still open.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    ChannelDecl, MappingDecl, MemoryRegionDecl, Program, ProtectionDomainDecl, System,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::{Namespace, SymbolTable};

/// A claim staked on a memory region, tracked so [`check_mr_exclusivity`] can
/// tell channel-buffer claims from explicit-mapping claims apart.
#[derive(Debug)]
enum MrClaim<'s> {
    /// The region backs an async channel's `via buf`, mapped into both of the
    /// channel's endpoints.
    ChannelBuffer {
        /// The channel declaration claiming the region.
        decl: &'s ChannelDecl,
        /// Source file the claim comes from, for diagnostics.
        filename: &'s str,
    },
    /// The region is named by an explicit `Mapping` in a PD program.
    Mapping {
        /// Name of the PD making the claim.
        pd: &'s str,
        /// The mapping declaration claiming the region.
        decl: &'s MappingDecl,
        /// Source file the claim comes from, for diagnostics.
        filename: &'s str,
    },
}

/// Run the name resolution pass over a project's symbol table.
///
/// # Errors
///
/// One diagnostic per undeclared reference and per memory-region
/// exclusivity violation, pointing back at the offending source location.
pub fn resolve(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    let system = table.system();
    let ast = system.ast();

    resolve_channel_refs(ast, &system.pds, &mut errors);
    resolve_system_refs(ast, &system.pds, &mut errors);

    let mut mr_claims: HashMap<&str, Vec<MrClaim>> = HashMap::new();
    resolve_channel_buffer_refs(ast, &system.mrs, &mut mr_claims, &mut errors);

    for (pd_name, scope) in table.programs() {
        resolve_pd(
            pd_name,
            scope.program().ast(),
            &system.mrs,
            &mut mr_claims,
            &mut errors,
        );
    }

    check_mr_exclusivity(&mr_claims, &mut errors);

    Diagnostics::finish(errors, ())
}

/// Check that every channel's sender/receiver names a declared PD.
fn resolve_channel_refs(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        if !pds.contains(&ch.sender) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': protection domain '{}' is not declared",
                    ch.name, ch.sender
                ),
                ch.sender_offset..ch.sender_offset + ch.sender.len(),
                system.filename.clone(),
            ));
        }
        if !pds.contains(&ch.receiver) {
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
fn resolve_system_refs(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    if let Some(sys) = &system.system {
        for (name, offset) in &sys.pds {
            if !pds.contains(name) {
                errors.push(Diagnostic::at(
                    format!("system composition: protection domain '{name}' is not declared"),
                    *offset..*offset + name.len(),
                    system.filename.clone(),
                ));
            }
        }
    }
}

/// Check that every channel buffer names a declared MR, and record the
/// channel as claiming that region.
fn resolve_channel_buffer_refs<'s>(
    system: &'s System,
    mrs: &Namespace<'s, MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        if !mrs.contains(&buffer.region) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': memory region '{}' is not declared",
                    ch.name, buffer.region
                ),
                ch.span.clone(),
                system.filename.clone(),
            ));
            continue;
        }
        mr_claims
            .entry(buffer.region.as_str())
            .or_default()
            .push(MrClaim::ChannelBuffer {
                decl: ch,
                filename: system.filename.as_str(),
            });
    }
}

/// Resolve names within a single PD program.
fn resolve_pd<'s>(
    pd_name: &'s str,
    program: &'s Program,
    mrs: &Namespace<'s, MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    let src = &program.filename;

    for mapping in &program.mappings {
        // ── Mapping memory region references ─────────────────────────────
        if !mrs.contains(&mapping.mem_region) {
            errors.push(Diagnostic::at(
                format!(
                    "mapping '{}' in PD '{}': memory region '{}' is not declared",
                    mapping.name, pd_name, mapping.mem_region
                ),
                mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
                src.clone(),
            ));
            continue;
        }

        mr_claims
            .entry(mapping.mem_region.as_str())
            .or_default()
            .push(MrClaim::Mapping {
                pd: pd_name,
                decl: mapping,
                filename: src.as_str(),
            });
    }

    //TODO: check if MR is used by channel as buffer or if it is mapped to another PD
}

/// Check that each memory region's uses are consistent: a channel-buffer
/// region is exclusive to that channel's endpoints and carries no explicit
/// `Mapping`; a region with only explicit `Mapping`s is exclusive to a
/// single PD.
fn check_mr_exclusivity(mr_claims: &HashMap<&str, Vec<MrClaim>>, errors: &mut Vec<Diagnostic>) {
    for (&mr_name, claims) in mr_claims {
        let channels: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                MrClaim::ChannelBuffer { decl, .. } => Some(decl.name.as_str()),
                MrClaim::Mapping { .. } => None,
            })
            .collect();
        let mapping_pds: HashSet<&str> = claims
            .iter()
            .filter_map(|c| match c {
                MrClaim::Mapping { pd, .. } => Some(*pd),
                MrClaim::ChannelBuffer { .. } => None,
            })
            .collect();
        // Report at the last-seen claim's location — enough to point the
        // user at one of the conflicting declarations.
        let (span, filename) = match claims.last().unwrap() {
            MrClaim::ChannelBuffer { decl, filename } => (decl.span.clone(), *filename),
            MrClaim::Mapping { decl, filename, .. } => (decl.span.clone(), *filename),
        };

        if !channels.is_empty() && !mapping_pds.is_empty() {
            errors.push(Diagnostic::at(
                format!(
                    "memory region '{mr_name}' backs channel(s) {channels:?} and is also explicitly mapped by PD(s) {mapping_pds:?}: a channel buffer region cannot also be explicitly mapped"
                ),
                span,
                filename.to_string(),
            ));
        } else if channels.len() > 1 {
            errors.push(Diagnostic::at(
                format!("memory region '{mr_name}' backs more than one channel: {channels:?}"),
                span,
                filename.to_string(),
            ));
        }
        // TODO: a non-buffer MR mapped by more than one PD (`mapping_pds.len() > 1`)
        // should also be rejected — plain shared memory belongs behind a channel
        // buffer instead. Not enforced yet. Device MRs (`phys_addr` set) are a
        // separate open question — hardware sharing may need its own exemption
        // rather than going through a channel at all.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Fiducia, PdProgram};
    use crate::parser::{parse_program, parse_system};
    use crate::pass::symtab::build;

    /// Parse a project, build its symbol table, and run `resolve`.
    fn check(fis: &str, pds: &[(&str, &str)]) -> Result<(), Diagnostics> {
        let mut system = parse_system(fis).unwrap();
        system.filename = "test.fis".into();
        let programs = pds
            .iter()
            .map(|(name, src)| {
                let mut program = parse_program(src).unwrap();
                program.filename = "test.fi".into();
                PdProgram {
                    pd_name: (*name).into(),
                    program,
                }
            })
            .collect();
        let fiducia = Fiducia { system, programs };
        let table = build(&fiducia).expect("no duplicates in resolve tests");
        resolve(&table)
    }

    #[test]
    fn test_no_clashes() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[(
                "pd1",
                r#"
import "eth.c" as eth;
Mapping reg(mr, 0x1000, "rw");
"#
            )],
        )
        .is_ok());
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let err = check(
            "ProtectionDomain pd1(100);\nChan ch = pd1 <-> missing;",
            &[],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("missing"));
        assert!(err.0[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let err = check("ProtectionDomain pd1(100);\nSystem = pd1 ||| ghost;", &[]).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let err = check(
            "ProtectionDomain pd1(100);",
            &[("pd1", r#"Mapping m(nonexistent, "rw");"#)],
        )
        .unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("nonexistent"));
    }

    // A non-buffer MR mapped by more than one PD is not yet rejected — see
    // the TODO in the module doc comment.
    #[test]
    fn test_mr_mapped_by_multiple_pds_currently_allowed() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[
                ("pd1", r#"Mapping m(mr, "rw");"#),
                ("pd2", r#"Mapping m(mr, "rw");"#),
            ],
        )
        .is_ok());
    }

    #[test]
    fn test_mr_multiple_mappings_same_pd_ok() {
        assert!(check(
            "MemoryRegion mr(0x1000);",
            &[(
                "pd1",
                r#"
Mapping a(mr, "rw");
Mapping b(mr, "r");
"#
            )],
        )
        .is_ok());
    }

    #[test]
    fn test_channel_buffer_mr_not_also_mapped() {
        let err = check(
            r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(100);
MemoryRegion mr(0x1000);
Chan ch = pd1 --> pd2 via mr;
"#,
            &[("pd1", r#"Mapping m(mr, "rw");"#)],
        )
        .unwrap_err();
        assert!(err
            .0
            .iter()
            .any(|d| d.to_string().contains("cannot also be explicitly mapped")));
    }
}
