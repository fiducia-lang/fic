//! Security type checking for information flow control.
//!
//! Validates that data flows respect the two-level security lattice (`Low`/`High`).
//! A mapping to a memory region must not expose high-security data at a low-security
//! level (downward flow). Runs after validation, before lowering.
//!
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

use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::SymbolTable;

/// Check information flow constraints across a project.
///
/// Detects illegal downward flows where a `High` memory region is accessed
/// through a `Low` mapping, which would leak confidential data.
///
/// Missing MR references are skipped (already caught by [`crate::pass::validate`]).
///
/// # Examples
///
/// Matching labels pass:
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::ast::PdProgram;
/// use fic::pass::typecheck::typecheck;
///
/// let system = parse_system("High MemoryRegion secret(0x1000);").unwrap();
/// let mut program = parse_program(r#"High Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let pd = PdProgram { pd_name: "pd1".into(), program };
/// let fiducia = fic::ast::Fiducia { system, programs: vec![pd] };
/// let table = fic::pass::symtab::build(&fiducia, fic::foreign::ForeignModules::none()).unwrap();
/// assert!(typecheck(&table).is_ok());
/// ```
///
/// Downward flow (High MR through Low mapping) is rejected:
///
/// ```
/// use fic::parser::{parse_system, parse_program};
/// use fic::ast::PdProgram;
/// use fic::pass::typecheck::typecheck;
///
/// let system = parse_system("High MemoryRegion secret(0x1000);").unwrap();
/// let mut program = parse_program(r#"Low Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let pd = PdProgram { pd_name: "pd1".into(), program };
/// let fiducia = fic::ast::Fiducia { system, programs: vec![pd] };
/// let table = fic::pass::symtab::build(&fiducia, fic::foreign::ForeignModules::none()).unwrap();
/// assert!(typecheck(&table).is_err());
/// ```
pub fn typecheck(table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    let mrs = &table.system().mrs;

    // Check each program's mappings for information flow violations.
    for (_, scope) in table.programs() {
        let program = scope.program().ast();
        for mapping in &program.mappings {
            let Some(mr) = mrs.get(&mapping.mem_region) else {
                continue; // missing MR — already caught by resolve
            };

            if !mr.security_label.flows_to(&mapping.security_label) {
                errors.push(Diagnostic::at(
                    format!(
                        "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                        mr.security_label, mr.name, mapping.security_label, mapping.name
                    ),
                    mapping.span.clone(),
                    program.filename.clone(),
                ));
            }
        }
    }

    Diagnostics::finish(errors, ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Fiducia, PdProgram, System};
    use crate::foreign::ForeignModules;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::symtab::build;

    fn run(system: System, programs: Vec<PdProgram>) -> Result<(), Diagnostics> {
        let fiducia = Fiducia { system, programs };
        let table =
            build(&fiducia, ForeignModules::none()).expect("no duplicates in typecheck tests");
        typecheck(&table)
    }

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
        let errs = run(system, vec![pd]).unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("information flow violation"));
    }

    #[test]
    fn low_mr_high_mapping_is_ok() {
        let system = parsed_system("Low MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"High Mapping m(buf, "rw");"#);
        assert!(run(system, vec![pd]).is_ok());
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
        assert!(run(system, vec![pd]).is_ok());
    }

    #[test]
    fn default_labels_are_ok() {
        let system = parsed_system("MemoryRegion buf(0x1000);");
        let pd = parsed_pd(r#"Mapping m(buf, "rw");"#);
        assert!(run(system, vec![pd]).is_ok());
    }

    #[test]
    fn no_programs_no_errors() {
        let system = parsed_system("High MemoryRegion secret(0x1000);");
        assert!(run(system, vec![]).is_ok());
    }
}
