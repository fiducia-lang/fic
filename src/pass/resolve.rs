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
//! - **Struct field types** (#69, #124, #239): every field names a primitive
//!   or a declared struct — a program-local struct may name system structs,
//!   never the reverse — and a channel's buffer payload names a *system*
//!   struct (communication types stay system-wide).
//! - **No recursive structs**, directly or indirectly, so every struct has
//!   a compile-time size (`pass::const_eval` relies on this).
//! - **No duplicate fields** within one struct.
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
use std::ops::Range;

use crate::ast::{
    ChannelDecl, MappingDecl, MemoryRegionDecl, Program, ProtectionDomainDecl, StructDecl, System,
    Type,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::{Decl, Namespace, SymbolTable};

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
    resolve_struct_refs(table, &mut errors);

    Diagnostics::finish(errors, ())
}

/// The one reference check, generic over the kind: `name` must denote a
/// declared `T` in `ns`. Otherwise reports
/// "`context`: <kind> 'name' is not declared" at `at` in `file`.
fn require<'s, T: Decl>(
    ns: &Namespace<'s, T>,
    name: &str,
    at: Range<usize>,
    context: &str,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) -> Option<&'s T> {
    let found = ns.get(name);
    if found.is_none() {
        errors.push(Diagnostic::at(
            format!("{context}: {} '{name}' is not declared", T::KIND),
            at,
            file.to_owned(),
        ));
    }
    found
}

/// Check that every channel's sender/receiver names a declared PD.
fn resolve_channel_refs(
    system: &System,
    pds: &Namespace<'_, ProtectionDomainDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    for ch in &system.channels {
        let context = format!("channel '{}'", ch.name);
        for (endpoint, offset) in [
            (&ch.sender, ch.sender_offset),
            (&ch.receiver, ch.receiver_offset),
        ] {
            require(
                pds,
                endpoint,
                offset..offset + endpoint.len(),
                &context,
                &system.filename,
                errors,
            );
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
            require(
                pds,
                name,
                *offset..*offset + name.len(),
                "system composition",
                &system.filename,
                errors,
            );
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
        if require(
            mrs,
            &buffer.region,
            ch.span.clone(),
            &format!("channel '{}'", ch.name),
            &system.filename,
            errors,
        )
        .is_none()
        {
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
        if require(
            mrs,
            &mapping.mem_region,
            mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
            &format!("mapping '{}' in PD '{}'", mapping.name, pd_name),
            src,
            errors,
        )
        .is_none()
        {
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

/// Struct field types and channel payloads name declared structs, and no
/// struct contains itself. System structs resolve against the system scope
/// only; a program's structs resolve against local ∪ system.
fn resolve_struct_refs(table: &SymbolTable<'_>, errors: &mut Vec<Diagnostic>) {
    let system = table.system();
    let fis = &system.ast().filename;
    let in_system = |name: &str| system.structs.get(name);

    for s in system.structs.iter() {
        check_struct_decl(s, &in_system, fis, errors);
    }
    for ch in &system.ast().channels {
        let Some(Type::Struct(name)) = ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) else {
            continue;
        };
        if !system.structs.contains(name) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': buffer payload type '{name}' is not a declared struct",
                    ch.name
                ),
                ch.span.clone(),
                fis.clone(),
            ));
        }
    }

    for (_, scope) in table.programs() {
        let fi = &scope.program().ast().filename;
        let in_scope = |name: &str| scope.struct_decl(name);
        for s in scope.program().structs.iter() {
            check_struct_decl(s, &in_scope, fi, errors);
        }
    }
}

/// One struct: every field type resolves through `lookup`, and following
/// struct-typed fields from `s` never returns to `s`.
fn check_struct_decl<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let mut seen = HashSet::new();
    for f in &s.fields {
        if !seen.insert(f.name.as_str()) {
            errors.push(Diagnostic::at(
                format!("struct '{}': duplicate field '{}'", s.name, f.name),
                f.span.clone(),
                file.to_owned(),
            ));
        }
        if let Some(name) = unresolved_struct(&f.ty, lookup) {
            errors.push(Diagnostic::at(
                format!(
                    "struct '{}': field '{}' has unknown type '{name}'",
                    s.name, f.name
                ),
                f.span.clone(),
                file.to_owned(),
            ));
        }
    }
    if let Some(path) = struct_cycle(s, lookup, &mut Vec::new()) {
        errors.push(Diagnostic::at(
            format!(
                "recursive struct: {} — a struct may not contain itself \
                 (directly or indirectly)",
                path.join(" → ")
            ),
            s.span.clone(),
            file.to_owned(),
        ));
    }
}

/// The first undeclared struct name reachable from a field type (peeling
/// array element types), or `None` if every named type resolves.
fn unresolved_struct<'a, 's>(
    ty: &'a Type,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
) -> Option<&'a str> {
    match ty {
        Type::Struct(name) => lookup(name).is_none().then_some(name.as_str()),
        Type::Array { elem, .. } => unresolved_struct(elem, lookup),
        Type::Primitive(_) => None,
    }
}

/// Depth-first walk over struct-typed fields; returns the cycle path
/// (`A → B → A`) the first time a struct on the current path recurs.
fn struct_cycle<'s>(
    s: &'s StructDecl,
    lookup: &dyn Fn(&str) -> Option<&'s StructDecl>,
    visiting: &mut Vec<String>,
) -> Option<Vec<String>> {
    if visiting.iter().any(|v| v == &s.name) {
        let mut path = visiting.clone();
        path.push(s.name.clone());
        return Some(path);
    }
    visiting.push(s.name.clone());
    for f in &s.fields {
        let mut ty = &f.ty;
        while let Type::Array { elem, .. } = ty {
            ty = elem;
        }
        if let Type::Struct(name) = ty {
            if let Some(inner) = lookup(name) {
                if let Some(path) = struct_cycle(inner, lookup, visiting) {
                    return Some(path);
                }
            }
        }
    }
    visiting.pop();
    None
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
        let fiducia = Fiducia {
            system,
            programs,
            foreign: Vec::new(),
        };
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

    // ── Struct field types, channel payloads, recursion (from pass::data) ──

    #[test]
    fn channel_payload_resolution() {
        assert!(check(
            r#"
struct Packet { id: uint32; }
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Packet>;
"#,
            &[],
        )
        .is_ok());

        let err = check(
            r#"
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Mystery>;
"#,
            &[],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared struct"));
    }

    #[test]
    fn duplicate_field_rejected() {
        let err = check("struct A { x: uint8; x: uint8; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("duplicate field"));
    }

    #[test]
    fn unknown_field_type_rejected() {
        let err = check("struct A { p: Mystery; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
    }

    #[test]
    fn array_of_unknown_element_rejected() {
        let err = check("struct Buf { items: Mystery[4]; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
    }

    #[test]
    fn recursive_struct_rejected() {
        let err = check("struct A { b: B; }\nstruct B { a: A; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
        assert!(err.0[0].to_string().contains("A → B → A"));
    }

    #[test]
    fn self_recursive_struct_rejected() {
        let err = check("struct A { next: A; }", &[]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
    }

    #[test]
    fn local_struct_unknown_field_type_rejected() {
        let err = check("", &[("pd1", "struct A { p: Mystery; }")]).unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Mystery'"));
        assert_eq!(err.0[0].filename(), Some("test.fi"));
    }

    #[test]
    fn recursive_local_struct_rejected() {
        let err = check("", &[("pd1", "struct A { next: A; }")]).unwrap_err();
        assert!(err.0[0].to_string().contains("recursive struct"));
    }

    #[test]
    fn local_struct_may_reference_system_struct() {
        assert!(check(
            "struct Packet { id: uint32; }",
            &[("pd1", "struct Rbd { flags: uint16; pkt: Packet; }")],
        )
        .is_ok());
    }

    #[test]
    fn system_struct_scope_is_per_program_not_polluted() {
        // A second program cannot see the first program's local struct.
        let err = check(
            "",
            &[
                ("pd1", "struct Rbd { flags: uint16; }"),
                ("pd2", "struct Tbd { r: Rbd; }"),
            ],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("unknown type 'Rbd'"));
    }

    #[test]
    fn local_struct_not_usable_as_channel_payload() {
        // Channel buffer payload types resolve against system structs only —
        // communication types stay system-wide (#239 item 2 revisits this).
        let err = check(
            r#"
Low MemoryRegion ring(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Async Chan c = pd1 --> pd2 via ring<Rbd>;
"#,
            &[("pd1", "struct Rbd { flags: uint16; }")],
        )
        .unwrap_err();
        assert!(err.0[0].to_string().contains("not a declared struct"));
    }
}
