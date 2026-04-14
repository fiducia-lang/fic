//! Security type checking for information flow control.
//!
//! Validates that data flows respect the two-level security lattice (`Low`/`High`).
//! A mapping to a memory region must not expose high-security data at a low-security
//! level (downward flow). Runs after validation, before lowering.
//!
//! <!-- spec-begin: Information-Flow Rules -->
//! ## Information-Flow Rules
//!
//! Fiducia enforces a two-level security lattice: `Low ≤ High`.
//! A mapping's label must be **≥** the label of its memory region.
//!
//! | Region label | Mapping label | Allowed? |
//! |-------------|---------------|----------|
//! | `Low`       | `Low`         | yes      |
//! | `Low`       | `High`        | yes (upward flow is safe) |
//! | `High`      | `High`        | yes      |
//! | `High`      | `Low`         | **no** — information leak |
//!
//! ```text
//! // .fis
//! High MemoryRegion secret(0x1000);
//! Low  MemoryRegion public(0x1000);
//!
//! // .fi
//! High Mapping a(secret, "r");    // OK
//! Low  Mapping b(public, "rw");   // OK
//! Low  Mapping c(secret, "r");    // ERROR: High region through Low mapping
//! ```
//! <!-- spec-end -->

use std::collections::HashMap;

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::{Declaration, MemoryRegionDecl, PdProgram, System};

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
/// assert!(typecheck(&system, &[pd]).is_ok());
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
/// assert!(typecheck(&system, &[pd]).is_err());
/// ```
pub fn typecheck(system: &System, programs: &[PdProgram]) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();

    // Collect declared memory regions by name
    let mut mr_map: HashMap<&str, &MemoryRegionDecl> = HashMap::new();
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

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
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
        let errs = typecheck(&system, &[pd]).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("information flow violation"));
    }

    #[test]
    fn low_mr_high_mapping_is_ok() {
        let system = parsed_system("Low MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"High Mapping m(buf, "rw");"#);
        assert!(typecheck(&system, &[pd]).is_ok());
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
        assert!(typecheck(&system, &[pd]).is_ok());
    }

    #[test]
    fn default_labels_are_ok() {
        let system = parsed_system("MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"Mapping m(buf, "rw");"#);
        assert!(typecheck(&system, &[pd]).is_ok());
    }

    #[test]
    fn no_programs_no_errors() {
        let system = parsed_system("High MemoryRegion secret(0x1000);");
        assert!(typecheck(&system, &[]).is_ok());
    }
}
