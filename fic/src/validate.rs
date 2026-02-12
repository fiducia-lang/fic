//! Cross-reference and semantic validation for parsed Fiducia projects.
//!
//! Validates that:
//! - Channel PD references name declared protection domains
//! - System composition PD references name declared protection domains
//! - Mapping memory region references name declared memory regions
//! - Explicit virtual addresses are page-aligned
//! - Virtual address ranges within a PD do not overlap

use std::collections::HashMap;

use crate::parser::ast::{Declaration, Program, System};
use crate::parser::error::ParseError;

/// A source file with its content and filename, used for error reporting.
pub struct SourceFile {
    /// The source text.
    pub content: String,
    /// The filename for diagnostics.
    pub filename: String,
}

/// Validate cross-references and semantic constraints across a project.
///
/// Checks channels/system declarations in the `.fis` against declared PDs,
/// and mapping declarations in `.fi` files against declared memory regions.
#[allow(clippy::implicit_hasher)]
pub fn validate(
    system: &System,
    system_source: &SourceFile,
    programs: &HashMap<String, (Program, SourceFile)>,
) -> Vec<ParseError> {
    let mut errors = Vec::new();

    // Collect declared names
    let mut pd_names: Vec<&str> = Vec::new();
    let mut mr_names: HashMap<&str, &crate::parser::ast::MemoryRegionDecl> = HashMap::new();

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
                        system_source.content.clone(),
                    )
                    .with_filename(&system_source.filename),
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
                        system_source.content.clone(),
                    )
                    .with_filename(&system_source.filename),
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
                            system_source.content.clone(),
                        )
                        .with_filename(&system_source.filename),
                    );
                }
            }
        }
    }

    // Validate mapping references in each program
    for (pd_name, (program, source)) in programs {
        validate_mappings(pd_name, program, source, &mr_names, &mut errors);
    }

    errors
}

fn validate_mappings(
    pd_name: &str,
    program: &Program,
    source: &SourceFile,
    mr_names: &HashMap<&str, &crate::parser::ast::MemoryRegionDecl>,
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
                    source.content.clone(),
                )
                .with_filename(&source.filename),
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
                        source.content.clone(),
                    )
                    .with_filename(&source.filename),
                );
            }

            // Register for overlap checking
            let size = mr.size.value();
            let start = vaddr.value();
            ranges.push((start, start + size, mapping.name.clone()));
        }
    }

    // Check for vaddr overlaps
    check_vaddr_overlaps(pd_name, source, &ranges, errors);
}

fn check_vaddr_overlaps(
    pd_name: &str,
    source: &SourceFile,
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
                        source.content.clone(),
                    )
                    .with_filename(&source.filename),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_system, parse_program};

    fn sys_source(content: &str) -> SourceFile {
        SourceFile {
            content: content.to_owned(),
            filename: "test.fis".to_owned(),
        }
    }

    fn prog_source(content: &str) -> SourceFile {
        SourceFile {
            content: content.to_owned(),
            filename: "test.fi".to_owned(),
        }
    }

    #[test]
    fn test_valid_system_no_errors() {
        let sys_input = r#"
MemoryRegion buf(0x1000);
ProtectionDomain pd1(100);
ProtectionDomain pd2(200);
Chan ch = pd1 <-> pd2;
System = pd1 ||| pd2;
"#;
        let system = parse_system(sys_input).unwrap();
        let errors = validate(&system, &sys_source(sys_input), &HashMap::new());
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn test_channel_references_undeclared_pd() {
        let sys_input = r#"
ProtectionDomain pd1(100);
Chan ch = pd1 <-> missing;
"#;
        let system = parse_system(sys_input).unwrap();
        let errors = validate(&system, &sys_source(sys_input), &HashMap::new());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("missing"));
        assert!(errors[0].to_string().contains("not declared"));
    }

    #[test]
    fn test_system_references_undeclared_pd() {
        let sys_input = r#"
ProtectionDomain pd1(100);
System = pd1 ||| ghost;
"#;
        let system = parse_system(sys_input).unwrap();
        let errors = validate(&system, &sys_source(sys_input), &HashMap::new());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("ghost"));
    }

    #[test]
    fn test_mapping_references_undeclared_mr() {
        let sys_input = r#"
ProtectionDomain pd1(100);
"#;
        let prog_input = r#"Mapping m(nonexistent, "rw");"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));
        let errors = validate(&system, &sys_source(sys_input), &programs);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("nonexistent"));
    }

    #[test]
    fn test_mapping_vaddr_not_aligned() {
        let sys_input = "MemoryRegion buf(0x1000);";
        let prog_input = r#"Mapping m(buf, 0x1001, "rw");"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));
        let errors = validate(&system, &sys_source(sys_input), &programs);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("not aligned"));
    }

    #[test]
    fn test_mapping_vaddr_overlap() {
        let sys_input = r#"
MemoryRegion mr1(0x2000);
MemoryRegion mr2(0x2000);
"#;
        let prog_input = r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));
        let errors = validate(&system, &sys_source(sys_input), &programs);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("overlaps"));
    }

    #[test]
    fn test_valid_mapping_no_overlap() {
        let sys_input = r#"
MemoryRegion mr1(0x1000);
MemoryRegion mr2(0x1000);
"#;
        let prog_input = r#"
Mapping m1(mr1, 0x1000, "rw");
Mapping m2(mr2, 0x2000, "rw");
"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));
        let errors = validate(&system, &sys_source(sys_input), &programs);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }
}
