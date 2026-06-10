//! Name resolution pass — detects identifier clashes within each protection domain.
//!
//! This pass runs after parsing and before validation. It checks that names are
//! unambiguous within their scope; validation then checks that the *values* assigned
//! to those names satisfy Microkit's structural constraints (e.g. channel ID ≤ 63).
//!
//! # Checks performed
//!
//! - **Duplicate mapping names** within a PD.
//! - **Duplicate constructor symbol names** within a PD.
//! - **Import alias / constructor symbol clash**: a setvar symbol that shadows an
//!   import alias is ambiguous and rejected.
//!
//! # Future checks (TODO)
//!
//! - Duplicate channel endpoint IDs within a PD (once explicit channel IDs are
//!   supported in `.fi` syntax).
//! - Cross-file binding: resolve mapping names used in constructor assignments to
//!   their `MemoryRegion` declarations in the `.fis` file.

use std::collections::{HashMap, HashSet};

use crate::error::{Diagnostic, Diagnostics};
use crate::parser::ast::PdProgram;
use crate::parser::expr::Expr;

/// Run the name resolution pass over all PD programs.
///
/// Returns `Err` if any clash is detected; the diagnostics point back to the
/// offending source locations.
pub fn resolve(programs: &[PdProgram]) -> Result<(), Diagnostics> {
    let mut errors = Vec::new();

    for pd in programs {
        resolve_pd(pd, &mut errors);
    }

    if errors.is_empty() {
        Ok(())
    } else {
        let mut diags = Diagnostics(errors);
        diags.resolve_sources();
        Err(diags)
    }
}

/// Resolve names within a single PD program.
fn resolve_pd(pd: &PdProgram, errors: &mut Vec<Diagnostic>) {
    let program = &pd.program;
    let src = &program.filename;

    // ── 1. Collect import aliases ────────────────────────────────────────────
    let mut import_aliases: HashSet<&str> = HashSet::new();
    for import in &program.imports {
        let alias = match import {
            crate::parser::ast::Import::CFile { alias, .. }
            | crate::parser::ast::Import::RustFile { alias, .. } => alias.as_str(),
        };
        import_aliases.insert(alias);
    }

    // ── 2. Duplicate mapping names ───────────────────────────────────────────
    let mut seen_mappings: HashMap<&str, usize> = HashMap::new();
    for mapping in &program.mappings {
        if let Some(&prev_offset) = seen_mappings.get(mapping.name.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "PD '{}': mapping '{}' declared more than once (first at offset {prev_offset})",
                    pd.pd_name, mapping.name
                ),
                mapping.span.clone(),
                src.clone(),
            ));
        } else {
            seen_mappings.insert(mapping.name.as_str(), mapping.span.start);
        }
    }

    // ── 3. Duplicate constructor symbols + alias clash ───────────────────────
    let mut seen_setvars: HashMap<&str, usize> = HashMap::new();
    for assign in &program.constructor {
        // Only bare mapping.field assignments produce ELF symbols; skip other exprs.
        if !matches!(&assign.rhs, Expr::Field { expr, .. } if matches!(expr.node, Expr::Var(_))) {
            continue;
        }

        // Clash with an import alias.
        if import_aliases.contains(assign.var.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "PD '{}': constructor symbol '{}' shadows an import alias",
                    pd.pd_name, assign.var
                ),
                assign.span.clone(),
                src.clone(),
            ));
        }

        // Duplicate symbol within the constructor.
        if let Some(&prev_offset) = seen_setvars.get(assign.var.as_str()) {
            errors.push(Diagnostic::at(
                format!(
                    "PD '{}': constructor symbol '{}' assigned more than once (first at offset {prev_offset})",
                    pd.pd_name, assign.var
                ),
                assign.span.clone(),
                src.clone(),
            ));
        } else {
            seen_setvars.insert(assign.var.as_str(), assign.span.start);
        }
    }

    // TODO: Duplicate channel endpoint IDs within a PD.
    //       Once `.fi` syntax supports explicit channel IDs (e.g. `Chan foo id=3;`),
    //       collect them here and reject duplicates before validation enforces the
    //       ≤ 63 upper bound.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{ast::PdProgram, parse_program};

    fn pd(src: &str, name: &str) -> PdProgram {
        let mut prog = parse_program(src).unwrap();
        prog.filename = "test.fi".into();
        PdProgram {
            pd_name: name.into(),
            program: prog,
        }
    }

    #[test]
    fn test_no_clashes() {
        let pds = [pd(
            r#"
import "eth.c" as eth;
Mapping reg(mr, 0x1000, "rw");
(): { eth_base = reg.vaddr; }
"#,
            "pd1",
        )];
        assert!(resolve(&pds).is_ok());
    }

    #[test]
    fn test_symbol_shadows_import_alias() {
        let pds = [pd(
            r#"
import "eth.c" as eth;
Mapping reg(mr, 0x1000, "rw");
(): { eth = reg.vaddr; }
"#,
            "pd1",
        )];
        let err = resolve(&pds).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("shadows an import alias"));
    }

    #[test]
    fn test_duplicate_constructor_symbol() {
        let pds = [pd(
            r#"
Mapping reg(mr, 0x1000, "rw");
(): {
    base = reg.vaddr;
    base = reg.paddr;
}
"#,
            "pd1",
        )];
        let err = resolve(&pds).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("assigned more than once"));
    }

    #[test]
    fn test_duplicate_mapping_name() {
        let pds = [pd(
            r#"
Mapping buf(mr1, 0x1000, "rw");
Mapping buf(mr2, 0x2000, "rw");
"#,
            "pd1",
        )];
        let err = resolve(&pds).unwrap_err();
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0].to_string().contains("declared more than once"));
    }
}
