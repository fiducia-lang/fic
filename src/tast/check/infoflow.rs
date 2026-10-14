//! Information flow over the declarations, on the two-level lattice `Low ≤ High`: a
//! mapping's label must be at least its memory region's, so a `High` region
//! is never read through a `Low` mapping.
//!
//! ```text
//! // .fis
//! High MemoryRegion secret(0x1000);
//! Low  MemoryRegion public(0x1000);
//!
//! // .fi
//! High Mapping a(secret, "r");    // OK
//! High Mapping b(public, "rw");   // OK: upward
//! Low  Mapping c(secret, "r");    // ERROR: High region through a Low mapping
//! ```

use crate::error::{Diagnostic, Diagnostics};
use crate::rast::Decls;

/// Check that no `High` memory region is mapped at `Low`.
///
/// # Errors
///
/// One diagnostic per such mapping, at the mapping.
///
/// # Examples
///
/// ```
/// use fic::ast::{Fiducia, PdProgram};
/// use fic::foreign::ForeignModules;
/// use fic::frontend::front_end;
/// use fic::parser::{parse_program, parse_system};
/// use fic::tast::check::infoflow::infoflow;
///
/// let flows = |label: &str| {
///     let system = parse_system("High MemoryRegion secret(0x1000); ProtectionDomain pd1(1);").unwrap();
///     let mut program = parse_program(&format!(r#"{label} Mapping m(secret, "rw");"#)).unwrap();
///     program.filename = "test.fi".into();
///     let fiducia = Fiducia { system, programs: vec![PdProgram { pd_name: "pd1".into(), program }] };
///     infoflow(&front_end(&fiducia, ForeignModules::new()).unwrap().tcx.decls)
/// };
/// assert!(flows("High").is_ok());
/// assert!(flows("Low").is_err());
/// ```
pub fn infoflow(decls: &Decls) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    for program in decls.programs.iter() {
        for mapping in program.mappings.iter() {
            let mr = &decls.mrs[mapping.region];
            if !mr.security_label.flows_to(&mapping.label) {
                errors.push(Diagnostic::at(
                    format!(
                        "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                        mr.security_label, mr.name, mapping.label, mapping.name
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
    use crate::tast::tree::built;

    /// The flows of one program `pd1` over the regions in `fis`.
    fn run(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let fis = format!("{fis}\nProtectionDomain pd1(1);");
        let (tcx, _, _) = built(&fis, &[("pd1", fi)]).expect("builds");
        infoflow(&tcx.decls)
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
    fn upward_matching_and_default_labels_are_ok() {
        for (fis, fi) in [
            (
                "Low MemoryRegion buf(0x1000);",
                r#"High Mapping m(buf, "rw");"#,
            ),
            (
                "High MemoryRegion secret(0x1000);\nLow MemoryRegion public(0x1000);",
                "High Mapping m1(secret, \"rw\");\nLow Mapping m2(public, \"rw\");",
            ),
            ("MemoryRegion buf(0x1000);", r#"Mapping m(buf, "rw");"#),
        ] {
            assert!(run(fis, fi).is_ok(), "{fi}");
        }
    }

    #[test]
    fn no_programs_no_errors() {
        let (tcx, _, _) = built("High MemoryRegion secret(0x1000);", &[]).expect("builds");
        assert!(infoflow(&tcx.decls).is_ok());
    }
}
