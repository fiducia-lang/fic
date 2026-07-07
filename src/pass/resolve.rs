//! Name resolution pass — checks that every identifier reference names
//! something declared, and that declarations within a scope are unambiguous.
//!
//! This pass runs after parsing and before materialize/typecheck. It is the
//! single home for name-resolution concerns; the [`SymbolTable`] it returns
//! is `pass::materialize`'s input, so materialize never has to re-derive the
//! memory-region declaration index resolve already built.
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
//! - **Duplicate mapping names** within a PD. Mapping names also derive the
//!   auto-emitted setvar symbols (`<mapping>_vaddr` etc.), so uniqueness here
//!   guarantees setvar symbol uniqueness too.
//! - **Memory region exclusivity**: a region backing a channel buffer may
//!   only be used by that channel, never by an explicit `Mapping`.
//! - **Explicit vaddr alignment**: a user-given `vaddr` must align to its
//!   region's page size. This is a pure fact about values already in the
//!   AST — no allocator, no ordering dependency — so it runs here,
//!   unconditionally for every target, rather than inside
//!   `pass::materialize` (which only some emit targets used to call).
//!
//! # Future checks (TODO)
//!
//! - Duplicate channel endpoint IDs within a PD (once explicit channel IDs are
//!   supported in `.fi` syntax).
//! - A non-buffer MR mapped by more than one PD should be rejected — plain
//!   shared memory belongs behind a channel buffer instead. Blocked on
//!   converting `tests/datadiode`'s directly-shared MRs to channel buffers,
//!   and on deciding whether device MRs (`phys_addr` set) are exempt.

use std::collections::{HashMap, HashSet};

use crate::ast::{ChannelDecl, MappingDecl, MemoryRegionDecl, PdProgram, System};
use crate::error::{Diagnostic, Diagnostics};

/// A claim staked on a memory region, tracked so [`check_mr_exclusivity`] can
/// tell channel-buffer claims from explicit-mapping claims apart.
#[derive(Debug)]
pub enum MrClaim<'s> {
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

/// Declaration index built by [`resolve`], consumed by
/// [`pass::materialize`](crate::pass::materialize) so it doesn't have to
/// re-derive a memory-region lookup from scratch.
///
/// Borrows from the `System`/`[PdProgram]` `resolve` was called with, so —
/// like [`materialize`](crate::pass::materialize::materialize)'s own
/// output — it must be used in the same scope it was computed in.
#[derive(Debug)]
pub struct SymbolTable<'s> {
    /// Memory region name -> declaration.
    pub mrs: HashMap<&'s str, &'s MemoryRegionDecl>,
    /// Memory region name -> every channel-buffer/mapping claim on it.
    pub mr_claims: HashMap<&'s str, Vec<MrClaim<'s>>>,
}

/// Run the name resolution pass over a system description and its PD programs.
///
/// Returns `Err` if any reference is undeclared or any clash is detected;
/// the diagnostics point back to the offending source locations. On success,
/// returns the [`SymbolTable`] built along the way.
pub fn resolve<'s>(
    system: &'s System,
    programs: &'s [PdProgram],
) -> Result<SymbolTable<'s>, Diagnostics> {
    let mut errors = Vec::new();

    let pd_names: HashSet<&str> = system
        .protection_domains
        .iter()
        .map(|pd| pd.name.as_str())
        .collect();
    let mrs: HashMap<&str, &MemoryRegionDecl> = system
        .memory_regions
        .iter()
        .map(|mr| (mr.name.as_str(), mr))
        .collect();

    resolve_channel_refs(system, &pd_names, &mut errors);
    resolve_system_refs(system, &pd_names, &mut errors);

    let mut mr_claims: HashMap<&str, Vec<MrClaim>> = HashMap::new();
    resolve_channel_buffer_refs(system, &mrs, &mut mr_claims, &mut errors);

    for pd in programs {
        resolve_pd(pd, &mrs, &mut mr_claims, &mut errors);
    }

    check_mr_exclusivity(&mr_claims, &mut errors);

    if errors.is_empty() {
        Ok(SymbolTable { mrs, mr_claims })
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

/// Check that every channel buffer names a declared MR, and record the
/// channel as claiming that region.
fn resolve_channel_buffer_refs<'s>(
    system: &'s System,
    mrs: &HashMap<&str, &MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        let Some(buffer) = &ch.buffer else { continue };
        if !mrs.contains_key(buffer.region.as_str()) {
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
    pd: &'s PdProgram,
    mrs: &HashMap<&str, &MemoryRegionDecl>,
    mr_claims: &mut HashMap<&'s str, Vec<MrClaim<'s>>>,
    errors: &mut Vec<Diagnostic>,
) {
    let program = &pd.program;
    let src = &program.filename;

    let mut seen_mappings: HashMap<&str, usize> = HashMap::new();
    for mapping in &program.mappings {
        // ── Duplicate mapping names ──────────────────────────────────────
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

        // ── Mapping memory region references ─────────────────────────────
        let Some(&mr) = mrs.get(mapping.mem_region.as_str()) else {
            errors.push(Diagnostic::at(
                format!(
                    "mapping '{}' in PD '{}': memory region '{}' is not declared",
                    mapping.name, pd.pd_name, mapping.mem_region
                ),
                mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
                src.clone(),
            ));
            continue;
        };

        // ── Explicit vaddr alignment ──────────────────────────────────────
        // Bounds/overlap checking still belongs to `pass::materialize`
        // (needs the allocator to know what else claimed the address
        // space); alignment is a standalone fact about this one value.
        if let Some(vaddr) = mapping.vaddr {
            if !vaddr.is_aligned(mr.page_size) {
                errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': vaddr {} is not aligned to page size {}",
                        mapping.name, pd.pd_name, vaddr, mr.page_size
                    ),
                    mapping.vaddr_offset..mapping.vaddr_offset + format!("{vaddr}").len(),
                    src.clone(),
                ));
            }
        }

        mr_claims
            .entry(mapping.mem_region.as_str())
            .or_default()
            .push(MrClaim::Mapping {
                pd: pd.pd_name.as_str(),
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
        // buffer instead. Not enforced yet: `tests/datadiode` maps several MRs
        // (e.g. `ring_buffer_outer`, `eth_outer_output`) across PDs directly;
        // that fixture needs converting to channel buffers first (separate PR).
        // Device MRs (`phys_addr` set, e.g. `eth_clk`) are a separate open
        // question — hardware sharing may need its own exemption rather than
        // going through a channel at all.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};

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

    // A non-buffer MR mapped by more than one PD is not yet rejected — see
    // the TODO in the module doc comment; `tests/datadiode` relies on this
    // today for MRs it shares without going through a channel.
    #[test]
    fn test_mr_mapped_by_multiple_pds_currently_allowed() {
        let system = sys("MemoryRegion mr(0x1000);");
        let pds = [
            pd(r#"Mapping m(mr, "rw");"#, "pd1"),
            pd(r#"Mapping m(mr, "rw");"#, "pd2"),
        ];
        assert!(resolve(&system, &pds).is_ok());
    }

    #[test]
    fn test_mr_multiple_mappings_same_pd_ok() {
        let system = sys("MemoryRegion mr(0x1000);");
        let pds = [pd(
            r#"
Mapping a(mr, "rw");
Mapping b(mr, "r");
"#,
            "pd1",
        )];
        assert!(resolve(&system, &pds).is_ok());
    }

    #[test]
    fn test_channel_buffer_mr_not_also_mapped() {
        let system = sys(r#"
ProtectionDomain pd1(100);
ProtectionDomain pd2(100);
MemoryRegion mr(0x1000);
Chan ch = pd1 --> pd2 via mr;
"#);
        let pds = [pd(r#"Mapping m(mr, "rw");"#, "pd1")];
        let err = resolve(&system, &pds).unwrap_err();
        assert!(err
            .0
            .iter()
            .any(|d| d.to_string().contains("cannot also be explicitly mapped")));
    }

    // --- Explicit vaddr alignment (moved from pass::materialize — #233) ---

    #[test]
    fn rejects_misaligned_explicit_vaddr() {
        let system = sys("MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);");
        let pds = [pd("Mapping m(buf, 0x1001, \"rw\");", "pd1")];
        let err = resolve(&system, &pds).unwrap_err();
        assert!(err.0.iter().any(|d| d.to_string().contains("not aligned")));
    }

    #[test]
    fn accepts_aligned_explicit_vaddr() {
        let system = sys("MemoryRegion buf(0x1000);\nProtectionDomain pd1(100);");
        let pds = [pd("Mapping m(buf, 0x1000, \"rw\");", "pd1")];
        assert!(resolve(&system, &pds).is_ok());
    }

    #[test]
    fn resolve_returns_symbol_table_with_mr_and_claims() {
        let system = sys("MemoryRegion mr(0x1000);");
        let pds = [pd(r#"Mapping m(mr, "rw");"#, "pd1")];
        let symtab = resolve(&system, &pds).unwrap();
        assert!(symtab.mrs.contains_key("mr"));
        assert_eq!(symtab.mr_claims.get("mr").map(Vec::len), Some(1));
    }
}
