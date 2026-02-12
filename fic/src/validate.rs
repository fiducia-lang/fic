//! Cross-reference and semantic validation for parsed Fiducia projects.
//!
//! Validates that:
//! - Channel PD references name declared protection domains
//! - System composition PD references name declared protection domains
//! - Mapping memory region references name declared memory regions
//! - Explicit virtual addresses are page-aligned
//! - Virtual address ranges within a PD do not overlap

use std::collections::HashMap;

use crate::parser::ast::{Declaration, MemoryRegionDecl, PdProgram, Program, System};
use crate::parser::error::ParseError;

/// Validate cross-references and semantic constraints across a project.
///
/// Checks channels/system declarations in the `.fis` against declared PDs,
/// and mapping declarations in `.fi` files against declared memory regions.
pub fn validate(system: &System, programs: &[PdProgram]) -> Vec<ParseError> {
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
                errors.push(
                    ParseError::new(
                        format!(
                            "channel '{}': protection domain '{}' is not declared",
                            ch.name, ch.pd_a
                        ),
                        ch.pd_a_offset..ch.pd_a_offset + ch.pd_a.len(),
                        system.source.clone(),
                    )
                    .with_filename(&system.filename),
                );
            }
            if !pd_names.contains(&ch.pd_b.as_str()) {
                errors.push(
                    ParseError::new(
                        format!(
                            "channel '{}': protection domain '{}' is not declared",
                            ch.name, ch.pd_b
                        ),
                        ch.pd_b_offset..ch.pd_b_offset + ch.pd_b.len(),
                        system.source.clone(),
                    )
                    .with_filename(&system.filename),
                );
            }
        }
    }

    // Validate system composition PD references
    for decl in &system.declarations {
        if let Declaration::System(sys) = decl {
            for (name, offset) in &sys.pds {
                if !pd_names.contains(&name.as_str()) {
                    errors.push(
                        ParseError::new(
                            format!(
                                "system composition: protection domain '{name}' is not declared"
                            ),
                            *offset..*offset + name.len(),
                            system.source.clone(),
                        )
                        .with_filename(&system.filename),
                    );
                }
            }
        }
    }

    // Validate mapping references in each program
    for pd in programs {
        validate_mappings(&pd.pd_name, &pd.program, &mr_names, &mut errors);
    }

    errors
}

fn validate_mappings(
    pd_name: &str,
    program: &Program,
    mr_names: &HashMap<&str, &MemoryRegionDecl>,
    errors: &mut Vec<ParseError>,
) {
    // Track mapped vaddr ranges for overlap detection
    let mut ranges: Vec<(u64, u64, String)> = Vec::new(); // (start, end, mapping_name)

    for mapping in &program.mappings {
        // Check MR reference exists
        let Some(mr) = mr_names.get(mapping.mem_region.as_str()) else {
            errors.push(
                ParseError::new(
                    format!(
                        "mapping '{}' in PD '{}': memory region '{}' is not declared",
                        mapping.name, pd_name, mapping.mem_region
                    ),
                    mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len(),
                    program.source.clone(),
                )
                .with_filename(&program.filename),
            );
            continue;
        };

        // Check vaddr alignment if explicit
        if let Some(vaddr) = mapping.vaddr {
            if !vaddr.is_aligned(mr.page_size) {
                errors.push(
                    ParseError::new(
                        format!(
                            "mapping '{}' in PD '{}': vaddr {} is not aligned to page size {}",
                            mapping.name, pd_name, vaddr, mr.page_size
                        ),
                        mapping.vaddr_offset..mapping.vaddr_offset + format!("{vaddr}").len(),
                        program.source.clone(),
                    )
                    .with_filename(&program.filename),
                );
            }

            // Register for overlap checking
            let size = mr.size.value();
            let start = vaddr.value();
            ranges.push((start, start + size, mapping.name.clone()));
        }
    }

    // Check for vaddr overlaps
    check_vaddr_overlaps(pd_name, program, &ranges, errors);
}

fn check_vaddr_overlaps(
    pd_name: &str,
    program: &Program,
    ranges: &[(u64, u64, String)],
    errors: &mut Vec<ParseError>,
) {
    for i in 0..ranges.len() {
        for j in (i + 1)..ranges.len() {
            let (a_start, a_end, ref a_name) = ranges[i];
            let (b_start, b_end, ref b_name) = ranges[j];
            if !(a_end <= b_start || b_end <= a_start) {
                errors.push(
                    ParseError::new(
                        format!(
                            "PD '{pd_name}': mapping '{a_name}' [{a_start:#x}..{a_end:#x}) overlaps with '{b_name}' [{b_start:#x}..{b_end:#x})"
                        ),
                        0..1,
                        program.source.clone(),
                    )
                    .with_filename(&program.filename),
                );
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
        system.source = input.to_owned();
        system
    }

    fn parsed_program(input: &str, pd_name: &str) -> PdProgram {
        let mut program = parse_program(input).unwrap();
        program.filename = "test.fi".to_owned();
        program.source = input.to_owned();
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
        let errors = validate(&system, &[]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let system = parsed_system(
            r#"
ProtectionDomain pd1(100);
Chan ch = pd1 <-> missing;
"#,
        );
        let errors = validate(&system, &[]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("missing"));
        assert!(errors[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let system = parsed_system(
            r#"
ProtectionDomain pd1(100);
System = pd1 ||| ghost;
"#,
        );
        let errors = validate(&system, &[]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let system = parsed_system("ProtectionDomain pd1(100);");
        let pd = parsed_program(r#"Mapping m(nonexistent, "rw");"#, "pd1");
        let errors = validate(&system, &[pd]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("nonexistent"));
    }

    #[test]
    fn test_mapping_vaddr_not_aligned() {
        let system = parsed_system("MemoryRegion buf(0x1000);");
        let pd = parsed_program(r#"Mapping m(buf, 0x1001, "rw");"#, "pd1");
        let errors = validate(&system, &[pd]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("not aligned"));
    }

    #[test]
    fn test_mapping_vaddr_overlap() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x2000);
MemoryRegion mr2(0x2000);
"#,
        );
        let pd = parsed_program(
            r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#,
            "pd1",
        );
        let errors = validate(&sys, &[pd]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("overlaps"));
    }

    #[test]
    fn test_valid_mapping_no_overlap() {
        let sys = parsed_system(
            r#"
MemoryRegion mr1(0x1000);
MemoryRegion mr2(0x1000);
"#,
        );
        let pd = parsed_program(
            r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#,
            "pd1",
        );
        let errors = validate(&sys, &[pd]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }
}
