//! Security type checking for information flow control.
//!
//! Validates that data flows respect the two-level security lattice (`Low`/`High`).
//! A mapping to a memory region must not expose high-security data at a low-security
//! level (downward flow). Runs after validation, before lowering.

use crate::parser::ast::{Declaration, PdProgram, System};
use crate::parser::error::{Diagnostic, Diagnostics};

/// Check information flow constraints across a project.
///
/// Detects illegal downward flows where a `High` memory region is accessed
/// through a `Low` mapping, which would leak confidential data.
///
/// Missing MR references are skipped (already caught by [`crate::validate`]).
///
/// # Examples
///
/// Matching labels pass:
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::parser::ast::PdProgram;
/// use fic::typecheck::typecheck;
///
/// let system = parse_system("High MemoryRegion secret(0x1000);").unwrap();
/// let mut program = parse_program(r#"High Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let pd = PdProgram { pd_name: "pd1".into(), program };
/// let diagnostics = typecheck(&system, &[pd]);
/// assert!(diagnostics.is_empty());
/// ```
///
/// Downward flow (High MR through Low mapping) is rejected:
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::parser::ast::PdProgram;
/// use fic::typecheck::typecheck;
///
/// let system = parse_system("High MemoryRegion secret(0x1000);").unwrap();
/// let mut program = parse_program(r#"Low Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let pd = PdProgram { pd_name: "pd1".into(), program };
/// let diagnostics = typecheck(&system, &[pd]);
/// assert!(!diagnostics.is_empty());
/// ```
pub fn typecheck(system: &System, programs: &[PdProgram]) -> Diagnostics {
    let mut errors = Vec::new();

    // Collect declared memory regions by name
    let mut mr_map: std::collections::HashMap<&str, &crate::parser::ast::MemoryRegionDecl> =
        std::collections::HashMap::new();
    for decl in &system.declarations {
        if let Declaration::MemoryRegion(mr) = decl {
            mr_map.insert(&mr.name, mr);
        }
    }

    // Check each program's mappings for information flow violations
    for pd in programs {
        for mapping in &pd.program.mappings {
            let Some(mr) = mr_map.get(mapping.mem_region.as_str()) else {
                continue; // missing MR — already caught by validate
            };

            if !mr.security_label.flows_to(&mapping.security_label) {
                errors.push(Diagnostic::at(
                    format!(
                        "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                        mr.security_label, mr.name, mapping.security_label, mapping.name
                    ),
                    mapping.span.clone(),
                    pd.program.filename.clone(),
                ));
            }
        }
    }

    Diagnostics(errors)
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

    fn parsed_pd(input: &str) -> PdProgram {
        let mut program = parse_program(input).unwrap();
        program.filename = "test.fi".to_owned();
        PdProgram {
            pd_name: "pd1".to_owned(),
            program,
        }
    }

    #[test]
    fn high_mr_low_mapping_is_error() {
        let system = parsed_system("High MemoryRegion secret(0x1000);");
        let pd = parsed_pd(r#"Low Mapping m(secret, "rw");"#);
        let errors = typecheck(&system, &[pd]);
        assert_eq!(errors.0.len(), 1);
        assert!(errors.0[0].to_string().contains("information flow violation"));
    }

    #[test]
    fn low_mr_high_mapping_is_ok() {
        let system = parsed_system("Low MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"High Mapping m(buf, "rw");"#);
        let errors = typecheck(&system, &[pd]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn matching_labels_are_ok() {
        let system = parsed_system(
            r#"
High MemoryRegion secret(0x1000);
Low MemoryRegion public(0x1000);
"#,
        );
        let pd = parsed_pd(
            r#"
High Mapping m1(secret, "rw");
Low Mapping m2(public, "rw");
"#,
        );
        let errors = typecheck(&system, &[pd]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn default_labels_are_ok() {
        let system = parsed_system("MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"Mapping m(buf, "rw");"#);
        let errors = typecheck(&system, &[pd]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }

    #[test]
    fn no_programs_no_errors() {
        let system = parsed_system("High MemoryRegion secret(0x1000);");
        let errors = typecheck(&system, &[]);
        assert!(errors.is_empty(), "Expected no errors, got: {errors:?}");
    }
}
