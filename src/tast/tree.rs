//! The root of the typed AST and [`build`], which types `rast`.
//!
//! [`Tast`] has `rast`'s shape, every node typed. Memory regions,
//! protection domains, mappings, entries and the composition type nothing
//! and are `rast`'s nodes, cloned. A declaration's id is its `rast` id:
//! any error fails the build, so on success every declaration was typed.

use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{MemoryRegionDecl, ProtectionDomainDecl};
use crate::error::Diagnostics;
use crate::foreign::ForeignModules;
use crate::rast::{
    self, ChanId, ConstId, IdVec, Idx, ModuleId, MrId, PdId, ProgId, Rast, StructId,
};

use super::program;
use super::system::{self, Layouts};
use super::ty::Values;
use super::{Channel, Const, Program, Struct};

/// A typed project.
#[derive(Debug, Clone, Serialize)]
pub struct Tast {
    /// The `.fis` file, for diagnostics.
    pub file: String,
    /// Memory regions, in source order.
    pub mrs: IdVec<MrId, MemoryRegionDecl>,
    /// Protection domains, in source order.
    pub pds: IdVec<PdId, ProtectionDomainDecl>,
    /// Channels, in source order.
    pub chans: IdVec<ChanId, Channel>,
    /// System structs, in source order.
    pub structs: IdVec<StructId, Struct>,
    /// System consts, in source order.
    pub consts: IdVec<ConstId, Const>,
    /// The `System =` composition, if written.
    pub composition: Option<rast::Composition>,
    /// One program per `.fi`, in file-discovery order.
    pub programs: IdVec<ProgId, Program>,
    /// Every imported file, by its normalised path: the key into
    /// [`ForeignModules`].
    pub modules: IdVec<ModuleId, PathBuf>,
}

impl Tast {
    /// The program implementing `pd`, if it has one.
    #[must_use]
    pub fn program(&self, pd: PdId) -> Option<&Program> {
        self.programs.iter().find(|p| p.pd == pd)
    }
}

/// Type the resolved AST of a project.
///
/// Returns the tree and its warnings.
///
/// # Errors
///
/// A const that does not fold or fit its declared type, a struct with no
/// fixed size, a declared type whose array length does not fold.
pub fn build(rast: &Rast, foreign: &ForeignModules) -> Result<(Tast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let layouts = Layouts::system(rast);
    let consts = system::consts(rast, &layouts, &mut errors);
    let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
    let structs = layouts.finish(&rast.structs, &values, &rast.file, &mut errors);
    let chans = system::channels(rast, &values, &mut errors);
    let programs: Vec<Option<Program>> = rast
        .programs
        .iter()
        .map(|p| program::build(rast, p, foreign, &values, &structs, &chans, &mut errors))
        .collect();
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        let mut errors = Diagnostics(errors);
        errors.resolve_sources();
        return Err(errors);
    }
    let tast = Tast {
        file: rast.file.clone(),
        mrs: rast.mrs.clone(),
        pds: rast.pds.clone(),
        chans: complete(&chans),
        structs: complete(&structs),
        consts: complete(&consts),
        composition: rast.composition.clone(),
        programs: programs.into_iter().map(|p| p.expect("built")).collect(),
        modules: rast.modules.clone(),
    };
    Ok((tast, warnings))
}

/// Every node of an arena that reported no error.
fn complete<I: Idx, T: Clone>(arena: &IdVec<I, Option<T>>) -> IdVec<I, T> {
    arena.iter().map(|n| n.clone().expect("built")).collect()
}

/// Test support: the typed AST of inline sources with no imports read.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Tast, Diagnostics), Diagnostics> {
    let (rast, _) = crate::rast::tree::built(fis, programs)?;
    build(&rast, ForeignModules::none())
}

/// Test support: as [`built`], with `pnk` read as the Pancake module
/// `io.pnk`.
#[cfg(test)]
pub(crate) fn built_with(
    fis: &str,
    programs: &[(&str, &str)],
    pnk: &str,
) -> Result<(Tast, Diagnostics), Diagnostics> {
    use std::path::Path;

    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::ForeignLang;
    use crate::parser::{parse_foreign, parse_program, parse_system};

    let mut system = parse_system(fis).expect("fis parses");
    system.filename = "test.fis".to_owned();
    let programs = programs
        .iter()
        .map(|(pd, src)| {
            let mut program = parse_program(src).expect("fi parses");
            program.filename = format!("{pd}.fi");
            program.resolve_imports_as_written();
            PdProgram {
                pd_name: (*pd).to_owned(),
                program,
            }
        })
        .collect();
    let fiducia = Fiducia { system, programs };
    let mut foreign = ForeignModules::new();
    foreign.insert(
        parse_foreign(
            pnk,
            Path::new("io.pnk"),
            PathBuf::from("io.pnk"),
            ForeignLang::Pancake,
            &[],
        )
        .expect("the Pancake source reads"),
    );
    let (rast, _) = rast::build(&fiducia, &foreign)?;
    build(&rast, &foreign)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Diagnostic;

    #[test]
    fn the_tree_keeps_rasts_shape_and_ids() {
        let (tast, warnings) = built(
            "struct S { a: byte; }\nconst N: int = 1;\nMemoryRegion mr(0x1000);
             ProtectionDomain a(1);\nProtectionDomain b(2);\nChan c = a --> b;\nSystem = a ||| b;",
            &[("a", "proc Init() { Skip; }"), ("b", "")],
        )
        .expect("builds");
        assert!(warnings.is_empty());
        assert_eq!(tast.file, "test.fis");
        assert_eq!(tast.mrs.len(), 1);
        assert_eq!(tast.pds.len(), 2);
        assert_eq!(tast.chans.len(), 1);
        assert_eq!(tast.structs.len(), 1);
        assert_eq!(tast.consts.len(), 1);
        assert_eq!(tast.composition.as_ref().map(|c| c.pds.len()), Some(2));
        assert_eq!(tast.programs.len(), 2);
        assert_eq!(
            tast.program(PdId::new(1)).map(|p| p.file.as_str()),
            Some("b.fi")
        );
        // Serialises, as `--emit=tast` needs.
        let json = serde_json::to_value(&tast).expect("serialises");
        assert_eq!(json["consts"][0]["value"], serde_json::json!({ "Int": 1 }));
        assert_eq!(json["structs"][0]["size"], 1);
    }

    #[test]
    fn every_error_is_reported_before_the_build_fails() {
        let err = built(
            "const A: int = B;\nconst B: int = 2;\nstruct S { n: int; }\nProtectionDomain a(1);",
            &[("a", "x: byte[A];")],
        )
        .expect_err("rejected");
        let messages: Vec<&str> = err.0.iter().map(Diagnostic::message).collect();
        assert_eq!(messages.len(), 3, "{messages:?}");
        assert!(messages[0].starts_with("constant 'A':"), "{messages:?}");
        assert!(messages[1].starts_with("struct 'S':"), "{messages:?}");
        assert!(messages[2].starts_with("variable 'x':"), "{messages:?}");
    }
}
