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
use crate::rast::Rast;

/// Check information flow constraints across a project.
///
/// Detects illegal downward flows where a `High` memory region is accessed
/// through a `Low` mapping, which would leak confidential data.
///
/// # Examples
///
/// Matching labels pass:
///
/// ```
/// use fic::ast::{Fiducia, PdProgram};
/// use fic::foreign::ForeignModules;
/// use fic::frontend::front_end;
/// use fic::parser::{parse_program, parse_system};
/// use fic::pass::infoflow::infoflow;
///
/// let system = parse_system("High MemoryRegion secret(0x1000); ProtectionDomain pd1(1);").unwrap();
/// let mut program = parse_program(r#"High Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let fiducia = Fiducia { system, programs: vec![PdProgram { pd_name: "pd1".into(), program }] };
/// let front = front_end(&fiducia, ForeignModules::none()).unwrap();
/// assert!(infoflow(&front.rast).is_ok());
/// ```
///
/// Downward flow (High MR through Low mapping) is rejected:
///
/// ```
/// use fic::ast::{Fiducia, PdProgram};
/// use fic::foreign::ForeignModules;
/// use fic::frontend::front_end;
/// use fic::parser::{parse_program, parse_system};
/// use fic::pass::infoflow::infoflow;
///
/// let system = parse_system("High MemoryRegion secret(0x1000); ProtectionDomain pd1(1);").unwrap();
/// let mut program = parse_program(r#"Low Mapping m(secret, "rw");"#).unwrap();
/// program.filename = "test.fi".into();
/// let fiducia = Fiducia { system, programs: vec![PdProgram { pd_name: "pd1".into(), program }] };
/// let front = front_end(&fiducia, ForeignModules::none()).unwrap();
/// assert!(infoflow(&front.rast).is_err());
/// ```
pub fn infoflow(rast: &Rast) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for program in rast.programs.iter() {
        for mapping in program.mappings.iter() {
            let mr = &rast.mrs[mapping.region];
            if !mr.label.flows_to(&mapping.label) {
                errors.push(Diagnostic::at(
                    format!(
                        "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                        mr.label, mr.name, mapping.label, mapping.name
                    ),
                    mapping.span.clone(),
                    program.file.clone(),
                ));
            }
        }
    }

    Diagnostics::finish(errors, ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rast::tree::built;

    /// The flows of one program `pd1` over the regions in `fis`.
    fn run(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let fis = format!("{fis}\nProtectionDomain pd1(1);");
        let (rast, _) = built(&fis, &[("pd1", fi)]).expect("builds");
        infoflow(&rast)
    }

    #[test]
    fn high_mr_low_mapping_is_error() {
        let errs = run(
            "High MemoryRegion secret(0x1000);",
            r#"Low Mapping m(secret, "rw");"#,
        )
        .unwrap_err();
        assert_eq!(errs.0.len(), 1);
        assert!(errs.0[0].to_string().contains("information flow violation"));
    }

    #[test]
    fn low_mr_high_mapping_is_ok() {
        assert!(run(
            "Low MemoryRegion buf(0x1000);",
            r#"High Mapping m(buf, "rw");"#
        )
        .is_ok());
    }

    #[test]
    fn matching_labels_are_ok() {
        assert!(run(
            "High MemoryRegion secret(0x1000);\nLow MemoryRegion public(0x1000);",
            "High Mapping m1(secret, \"rw\");\nLow Mapping m2(public, \"rw\");",
        )
        .is_ok());
    }

    #[test]
    fn default_labels_are_ok() {
        assert!(run("MemoryRegion buf(0x1000);", r#"Mapping m(buf, "rw");"#).is_ok());
    }

    #[test]
    fn no_programs_no_errors() {
        let (rast, _) = built("High MemoryRegion secret(0x1000);", &[]).expect("builds");
        assert!(infoflow(&rast).is_ok());
    }
}
