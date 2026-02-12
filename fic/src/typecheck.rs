//! Security type checking for information flow control.
//!
//! Validates that data flows respect the two-level security lattice (`Low`/`High`).
//! A mapping to a memory region must not expose high-security data at a low-security
//! level (downward flow). Runs after validation, before lowering.

use std::collections::HashMap;

use crate::parser::ast::{Declaration, Program, System};
use crate::parser::error::ParseError;
use crate::parser::validate::SourceFile;

/// Check information flow constraints across a project.
///
/// Detects illegal downward flows where a `High` memory region is accessed
/// through a `Low` mapping, which would leak confidential data.
///
/// Missing MR references are skipped (already caught by [`crate::parser::validate`]).
#[allow(clippy::implicit_hasher)]
pub fn typecheck(
    system: &System,
    _system_source: &SourceFile,
    programs: &HashMap<String, (Program, SourceFile)>,
) -> Vec<ParseError> {
    let mut errors = Vec::new();

    // Collect declared memory regions by name
    let mut mr_map: HashMap<&str, &crate::parser::ast::MemoryRegionDecl> = HashMap::new();
    for decl in &system.declarations {
        if let Declaration::MemoryRegion(mr) = decl {
            mr_map.insert(&mr.name, mr);
        }
    }

    // Check each program's mappings for information flow violations
    for (program, source) in programs.values() {
        for mapping in &program.mappings {
            let Some(mr) = mr_map.get(mapping.mem_region.as_str()) else {
                continue; // missing MR — already caught by validate
            };

            if !mr.security_label.flows_to(&mapping.security_label) {
                errors.push(
                    ParseError::new(
                        format!(
                            "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                            mr.security_label, mr.name, mapping.security_label, mapping.name
                        ),
                        mapping.span.clone(),
                        source.content.clone(),
                    )
                    .with_filename(&source.filename),
                );
            }
        }
    }

    errors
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
    fn high_mr_low_mapping_is_error() {
        let sys_input = "High MemoryRegion secret(0x1000);";
        let prog_input = r#"Low Mapping m(secret, "rw");"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));

        let errors = typecheck(&system, &sys_source(sys_input), &programs);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].to_string().contains("information flow violation"));
    }

    #[test]
    fn low_mr_high_mapping_is_ok() {
        let sys_input = "Low MemoryRegion buf(0x1000);";
        let prog_input = r#"High Mapping m(buf, "rw");"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));

        let errors = typecheck(&system, &sys_source(sys_input), &programs);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn matching_labels_are_ok() {
        let sys_input = r#"
High MemoryRegion secret(0x1000);
Low MemoryRegion public(0x1000);
"#;
        let prog_input = r#"
High Mapping m1(secret, "rw");
Low Mapping m2(public, "rw");
"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));

        let errors = typecheck(&system, &sys_source(sys_input), &programs);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn default_labels_are_ok() {
        let sys_input = "MemoryRegion buf(0x1000);";
        let prog_input = r#"Mapping m(buf, "rw");"#;
        let system = parse_system(sys_input).unwrap();
        let program = parse_program(prog_input).unwrap();
        let mut programs = HashMap::new();
        programs.insert("pd1".to_owned(), (program, prog_source(prog_input)));

        let errors = typecheck(&system, &sys_source(sys_input), &programs);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn no_programs_no_errors() {
        let sys_input = "High MemoryRegion secret(0x1000);";
        let system = parse_system(sys_input).unwrap();

        let errors = typecheck(&system, &sys_source(sys_input), &HashMap::new());
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }
}
