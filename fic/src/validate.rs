//! Cross-reference and semantic validation for parsed Fiducia projects.
//!
//! Validates that:
//! - Channel PD references name declared protection domains
//! - System composition PD references name declared protection domains
//! - Mapping memory region references name declared memory regions
//! - Explicit virtual addresses are page-aligned
//! - Virtual address ranges within a PD do not overlap
//!
//! <!-- spec-begin: Validation Rules -->
//! ## Validation Rules
//!
//! The compiler enforces the following constraints after parsing:
//!
//! **Memory regions (`.fis`)**
//! - `size` must be a multiple of `pageSize`
//! - `physAddr`, if given, must be aligned to `pageSize`
//!
//! **Channels (`.fis`)**
//! - Both PD names must be declared with `ProtectionDomain` in the same `.fis` file
//!
//! **System declaration (`.fis`)**
//! - Every PD name must be declared with `ProtectionDomain` in the same `.fis` file
//!
//! **Mappings (`.fi`)**
//! - The `memRegion` name must be declared with `MemoryRegion` in the `.fis` file
//! - Explicit `vaddr`, if given, must be aligned to the region's `pageSize`
//! - Virtual address ranges of all mappings within a PD must not overlap
//!   (mappings without an explicit `vaddr` are auto-allocated to a non-overlapping address)
//! <!-- spec-end -->

use std::collections::HashMap;
use std::ops::Range;

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::allocator::VAddrAllocator;
use crate::parser::ast::{AssignRhs, Declaration, MemoryRegionDecl, PdProgram, Program, System};
use crate::parser::datatypes::Address;

/// Validate cross-references and semantic constraints across a project.
///
/// Checks channels/system declarations in the `.fis` against declared PDs,
/// and mapping declarations in `.fi` files against declared memory regions.
/// Also allocates virtual addresses for mappings that omit them.
///
/// # Examples
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::parser::ast::PdProgram;
/// use fic::validate::validate;
///
/// let system = parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert!(validate(&system, &mut []).is_ok());
/// ```
///
/// Undeclared references produce diagnostics:
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::parser::ast::PdProgram;
/// use fic::validate::validate;
///
/// let system = parse_system("Chan ch = pd1 <-> pd2;").unwrap();
/// assert!(validate(&system, &mut []).is_err());
/// ```
pub fn validate(system: &System, programs: &mut [PdProgram]) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();

    // Collect declared names
    let mut pd_names: Vec<&str> = Vec::new();
    let mut mr_names: HashMap<&str, &MemoryRegionDecl> = HashMap::new();

    for decl in &system.declarations {
        match decl {
            Declaration::ProtectionDomain(pd) => {
                pd_names.push(&pd.name);
            }
            Declaration::MemoryRegion(mr) => {
                mr_names.insert(&mr.name, mr);
            }
            _ => {}
        }
    }

    // Validate channel PD references
    for decl in &system.declarations {
        if let Declaration::Channel(ch) = decl {
            if !pd_names.contains(&ch.pd_a.as_str()) {
                errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': protection domain '{}' is not declared",
                        ch.name, ch.pd_a
                    ),
                    ch.pd_a_offset..ch.pd_a_offset + ch.pd_a.len(),
                    system.filename.clone(),
                ));
            }
            if !pd_names.contains(&ch.pd_b.as_str()) {
                errors.push(Diagnostic::at(
                    format!(
                        "channel '{}': protection domain '{}' is not declared",
                        ch.name, ch.pd_b
                    ),
                    ch.pd_b_offset..ch.pd_b_offset + ch.pd_b.len(),
                    system.filename.clone(),
                ));
            }
        }
    }

    // Validate system composition PD references
    for decl in &system.declarations {
        if let Declaration::System(sys) = decl {
            for (name, offset) in &sys.pds {
                if !pd_names.contains(&name.as_str()) {
                    errors.push(Diagnostic::at(
                        format!("system composition: protection domain '{name}' is not declared"),
                        *offset..*offset + name.len(),
                        system.filename.clone(),
                    ));
                }
            }
        }
    }

    // Validate mapping references and allocate missing vaddrs in each program
    for pd in programs.iter_mut() {
        validate_mappings(&pd.pd_name, &mut pd.program, &mr_names, &mut errors);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

/// Validate mappings in a single PD program against declared memory regions.
///
/// Checks that each mapping references a declared MR, that explicit virtual
/// addresses are page-aligned, allocates missing vaddrs, and detects overlaps.
fn validate_mappings(
    pd_name: &str,
    program: &mut Program,
    mr_names: &HashMap<&str, &MemoryRegionDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    // First pass: validate references and alignment, collect info for allocation
    let mut needs_allocation = false;
    for mapping in &program.mappings {
        let Some(mr) = mr_names.get(mapping.mem_region.as_str()) else {
            errors.push(Diagnostic::at(
                format!(
                    "mapping '{}' in PD '{}': memory region '{}' is not declared",
                    mapping.name, pd_name, mapping.mem_region
                ),
                mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
                program.filename.clone(),
            ));
            continue;
        };

        if let Some(vaddr) = mapping.vaddr {
            if !vaddr.is_aligned(mr.page_size) {
                errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': vaddr {} is not aligned to page size {}",
                        mapping.name, pd_name, vaddr, mr.page_size
                    ),
                    mapping.vaddr_offset..mapping.vaddr_offset + format!("{vaddr}").len(),
                    program.filename.clone(),
                ));
            }
        } else {
            needs_allocation = true;
        }
    }

    // Allocate missing vaddrs
    if needs_allocation {
        let mut allocator = VAddrAllocator::new(
            VAddrAllocator::DEFAULT_BASE,
            VAddrAllocator::DEFAULT_USER_TOP,
            VAddrAllocator::DEFAULT_STACK_SIZE,
        );

        // Register all explicit vaddr ranges
        for mapping in &program.mappings {
            if let Some(vaddr) = mapping.vaddr {
                if let Some(mr) = mr_names.get(mapping.mem_region.as_str()) {
                    allocator.register(vaddr.value(), mr.size.value());
                }
            }
        }

        // Allocate for mappings missing a vaddr
        for mapping in &mut program.mappings {
            if mapping.vaddr.is_some() {
                continue;
            }
            let Some(mr) = mr_names.get(mapping.mem_region.as_str()) else {
                continue; // already reported above
            };
            let size = mr.size.value();
            let alignment = mr.page_size.value();
            match allocator.allocate(size, alignment) {
                Some(addr) => mapping.vaddr = Some(Address::new(addr)),
                None => errors.push(Diagnostic::at(
                    format!(
                        "mapping '{}' in PD '{}': failed to allocate vaddr (out of address space)",
                        mapping.name, pd_name
                    ),
                    mapping.span.clone(),
                    program.filename.clone(),
                )),
            }
        }
    }

    // Collect all ranges (explicit + allocated) for overlap check
    let mut ranges: Vec<(u64, u64, String, Range<usize>)> = Vec::new();
    for mapping in &program.mappings {
        if let Some(vaddr) = mapping.vaddr {
            if let Some(mr) = mr_names.get(mapping.mem_region.as_str()) {
                let size = mr.size.value();
                let start = vaddr.value();
                ranges.push((
                    start,
                    start + size,
                    mapping.name.clone(),
                    mapping.span.clone(),
                ));
            }
        }
    }

    check_vaddr_overlaps(pd_name, program, &ranges, errors);

    // Validate constructor: each MappingField must reference a declared mapping
    for assign in &program.constructor {
        if let AssignRhs::MappingField { mapping, .. } = &assign.rhs {
            if !program.mappings.iter().any(|m| m.name == *mapping) {
                errors.push(Diagnostic::at(
                    format!("constructor in PD '{pd_name}': mapping '{mapping}' is not declared"),
                    assign.span.clone(),
                    program.filename.clone(),
                ));
            }
        }
    }
}

/// Report an error for each mapping whose vaddr range overlaps an earlier one.
fn check_vaddr_overlaps(
    pd_name: &str,
    program: &Program,
    ranges: &[(u64, u64, String, Range<usize>)],
    errors: &mut Vec<Diagnostic>,
) {
    let mut reported = vec![false; ranges.len()];
    for j in 1..ranges.len() {
        for i in 0..j {
            if reported[j] {
                break;
            }
            let (a_start, a_end, ref a_name, _) = ranges[i];
            let (b_start, b_end, ref b_name, ref b_span) = ranges[j];
            if a_end > b_start && b_end > a_start {
                errors.push(Diagnostic::at(
                    format!(
                        "PD '{pd_name}': mapping '{b_name}' [{b_start:#x}..{b_end:#x}) overlaps with mapping '{a_name}' [{a_start:#x}..{a_end:#x})"
                    ),
                    b_span.clone(),
                    program.filename.clone(),
                ));
                reported[j] = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_program, parse_system};

    fn parsed_system(input: &str) -> System {
        let mut system = parse_system(input).unwrap();
        system.filename = "test.fis".to_owned();
        system
    }

    fn parsed_program(input: &str, pd_name: &str) -> PdProgram {
        let mut program = parse_program(input).unwrap();
        program.filename = "test.fi".to_owned();
        PdProgram {
            pd_name: pd_name.to_owned(),
            program,
        }
    }

    #[test]
    fn test_valid_system_no_errors() {
        let system = parsed_system(
            r#"
MemoryRegion buf(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Chan ch = pd1 <-> pd2;
System = pd1 ||| pd2;
"#,
        );
        assert!(validate(&system, &mut []).is_ok());
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let system = parsed_system(
            r#"
ProtectionDomain pd1(100);
Chan ch = pd1 <-> missing;
"#,
        );
        let errs = validate(&system, &mut []).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("missing"));
        assert!(errs.0[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let system = parsed_system(
            r#"
ProtectionDomain pd1(100);
System = pd1 ||| ghost;
"#,
        );
        let errs = validate(&system, &mut []).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let system = parsed_system("ProtectionDomain pd1(100);");
        let mut pds = [parsed_program(r#"Mapping m(nonexistent, "rw");"#, "pd1")];
        let errs = validate(&system, &mut pds).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("nonexistent"));
    }

    #[test]
    fn test_mapping_vaddr_not_aligned() {
        let system = parsed_system("MemoryRegion buf(0x1000);");
        let mut pds = [parsed_program(r#"Mapping m(buf, 0x1001, "rw");"#, "pd1")];
        let errs = validate(&system, &mut pds).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("not aligned"));
    }

    #[test]
    fn test_mapping_vaddr_overlap() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x2000);
MemoryRegion mr2(0x2000);
"#,
        );
        let mut pds = [parsed_program(
            r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#,
            "pd1",
        )];
        let errs = validate(&sys, &mut pds).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("overlaps"));
    }

    #[test]
    fn test_valid_mapping_no_overlap() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x1000);
MemoryRegion mr2(0x1000);
"#,
        );
        let mut pds = [parsed_program(
            r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#,
            "pd1",
        )];
        assert!(validate(&sys, &mut pds).is_ok());
    }

    #[test]
    fn test_allocate_missing_vaddrs() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x1000);
MemoryRegion mr2(0x2000);
"#,
        );
        let mut pds = [parsed_program(
            r#"
Mapping m1(mr1, "rw");
Mapping m2(mr2, "rw");
"#,
            "pd1",
        )];
        assert!(validate(&sys, &mut pds).is_ok());
        // Both should have been allocated
        let m1_vaddr = pds[0].program.mappings[0].vaddr.unwrap().value();
        let m2_vaddr = pds[0].program.mappings[1].vaddr.unwrap().value();
        assert_eq!(m1_vaddr, VAddrAllocator::DEFAULT_BASE);
        assert_eq!(m2_vaddr, VAddrAllocator::DEFAULT_BASE + 0x1000);
    }

    #[test]
    fn test_allocate_skips_explicit_vaddrs() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x1000);
MemoryRegion mr2(0x1000);
"#,
        );
        // m1 has explicit vaddr at DEFAULT_BASE, m2 should be allocated after it
        let mut pds = [parsed_program(
            &format!(
                r#"
Mapping m1(mr1, {:#x}, "rw");
Mapping m2(mr2, "rw");
"#,
                VAddrAllocator::DEFAULT_BASE
            ),
            "pd1",
        )];
        assert!(validate(&sys, &mut pds).is_ok());
        let m2_vaddr = pds[0].program.mappings[1].vaddr.unwrap().value();
        assert_eq!(m2_vaddr, VAddrAllocator::DEFAULT_BASE + 0x1000);
    }
}
