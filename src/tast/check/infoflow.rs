//! Information flow over `tast`, on the two-level lattice `Low ≤ High`: a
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
use crate::tast::TyEnv;

/// Check that no `High` memory region is mapped at `Low`.
///
/// # Errors
///
/// One diagnostic per such mapping, at the mapping.
///
/// # Examples
///
/// ```
/// use fic::ast::Fiducia;
/// use fic::foreign::ForeignModules;
/// use fic::parser::{parse_program, parse_system};
/// use fic::tast::check::infoflow::infoflow;
///
/// // The check reads the typed tree; the declarations alone type it.
/// let flows = |label: &str| {
///     let system = parse_system("High MemoryRegion secret(0x1000); ProtectionDomain pd1(1);").unwrap();
///     let program = parse_program(&format!(r#"{label} Mapping m(secret, "rw");"#)).unwrap();
///     // One program per protection domain, by position.
///     let fiducia = Fiducia { system, programs: vec![program] };
///     let (env, tenv) = fic::frontend::data_layer(&fiducia).unwrap();
///     let (rast, _) = fic::rast::build(&fiducia, env, &mut ForeignModules::new()).unwrap();
///     let (tast, _) = fic::tast::build(rast, tenv).unwrap();
///     infoflow(&tast.tenv)
/// };
/// assert!(flows("High").is_ok());
/// assert!(flows("Low").is_err());
/// ```
pub fn infoflow(tenv: &TyEnv) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();
    // A channel buffer's mapping takes its region's label, so only a
    // program's own mapping can fail, reported in its `.fi`.
    for mapping in tenv.mappings.iter() {
        let mr = &tenv.mrs[mapping.region];
        if !mr.security_label.flows_to(&mapping.label) {
            errors.push(Diagnostic::at(
                format!(
                    "information flow violation: {} memory region '{}' is accessed through {} mapping '{}'",
                    mr.security_label, mr.name, mapping.label, mapping.name
                ),
                mapping.span.clone(),
                &tenv.pds[mapping.pd].fi,
            ));
        }
    }
    Diagnostics::finish(errors, ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tast::env::built;

    /// The flows of one program `pd1` over the regions in `fis`.
    fn run(fis: &str, fi: &str) -> Result<(), Diagnostics> {
        let fis = format!("{fis}\nProtectionDomain pd1(1);");
        let (tast, _) = built(&fis, &[("pd1", fi)]).expect("builds");
        infoflow(&tast.tenv)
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
        let (tast, _) = built("High MemoryRegion secret(0x1000);", &[]).expect("builds");
        assert!(infoflow(&tast.tenv).is_ok());
    }
}
