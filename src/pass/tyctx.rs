//! The typing context by name, [`TypingContext`]: Σ, Γ, event signatures
//! and Φ, read off `tast` for the backends that read it until they read
//! `tast`. [`project`] checks nothing: `tast` typed every declaration and
//! every import's signatures; the modules give only the functions' names.

use crate::ast::PrimitiveType;
use crate::foreign::ForeignModules;
use crate::tast::Tast;
use crate::ty::context::TypingContext;
use crate::ty::Ty;

/// The typing context of the project `tast` typed. A mapping's element
/// type is a byte (no surface annotation yet); Φ is each import's
/// signatures `tast` could express, by the functions' names.
#[must_use]
pub fn project(tast: &Tast, foreign: &ForeignModules) -> TypingContext {
    let mut cx = TypingContext::new();
    let byte = || Ty::Prim(PrimitiveType::Byte);

    // Σ — channels and IRQs.
    for ch in tast.chans.iter() {
        cx.system_mut()
            .chans
            .insert(ch.name.clone(), ch.payload.named(tast, None));
    }
    for pd in tast.pds.iter() {
        if let Some(irq) = pd.irq {
            cx.system_mut().irqs.insert(pd.name.clone(), irq);
        }
    }

    // Per-program: Σ mappings, Γ, event signatures, Φ.
    for program in tast.programs.iter() {
        let pd_name = tast.pds[program.pd].name.as_str();
        for m in program.mappings.iter() {
            cx.system_mut()
                .mappings
                .entry(pd_name.to_owned())
                .or_default()
                .insert(m.name.clone(), byte());
        }
        let types = cx.program_mut(pd_name);
        for g in program.globals.iter() {
            types
                .gamma
                .insert(g.name.clone(), g.ty.named(tast, Some(program)));
        }
        for evt in program.events.iter() {
            let sig = evt
                .carriers
                .iter()
                .map(|&c| evt.locals[c].ty.named(tast, Some(program)))
                .collect();
            types.events.insert(evt.name.clone(), sig);
        }
        for import in program.imports.iter() {
            let Some(module) = foreign.get(&tast.modules[import.module]) else {
                continue; // file not read — `load` reported that
            };
            let ffi = module
                .ffi
                .iter()
                .zip(&import.phi)
                .filter_map(|(f, sig)| {
                    let sig = sig.as_ref().ok()?;
                    Some((f.name.clone(), sig.named(tast, Some(program))))
                })
                .collect();
            types.phi.insert(import.alias.clone(), ffi);
        }
    }
    cx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::rast::build as build_rast;
    use crate::tast::{build as build_tast, Tast};
    use std::path::{Path, PathBuf};

    /// A project from inline sources plus its loaded C modules, imports
    /// resolved as written (the driver's normalisation is the identity here).
    fn sources(
        fis: &str,
        programs: &[(&str, &str)],
        foreign: &[(&str, &str)],
    ) -> (Fiducia, ForeignModules) {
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
        let mut modules = ForeignModules::new();
        for (path, src) in foreign {
            let lang = if Path::new(path).extension().is_some_and(|x| x == "pnk") {
                ForeignLang::Pancake
            } else {
                ForeignLang::C
            };
            modules.insert(
                parse_foreign(src, Path::new(path), PathBuf::from(path), lang, &[]).unwrap_or_else(
                    |e| panic!("failed to read {path} (libclang must be installed for .h/.c): {e}"),
                ),
            );
        }
        (Fiducia { system, programs }, modules)
    }

    /// The typed AST of a project these tests expect to type.
    fn resolved(f: &Fiducia, foreign: &ForeignModules) -> Tast {
        let (rast, _) = build_rast(f, foreign).expect("resolves");
        build_tast(&rast, foreign).expect("types").0
    }

    #[test]
    fn chan_ty_defaults_and_struct_payloads() {
        let (f, f_foreign) = sources(
            "struct Slot { len: uint32; addr: uint64; }\nMemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\nChan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
            &[],
            &[],
        );
        let tast = resolved(&f, &f_foreign);
        let cx = project(&tast, &f_foreign);
        assert_eq!(cx.chan_ty("bare"), Some(&Ty::Prim(PrimitiveType::UInt8)));
        assert_eq!(cx.chan_ty("typed"), Some(&Ty::Struct("Slot".to_owned())));
    }

    #[test]
    fn per_program_environments_are_populated() {
        let fis = "Low MemoryRegion m(0x1000, 0x1000);\nProtectionDomain a(10, 5);";
        let fi = "import \"c/x.h\" as impl;\n\
                  Low Mapping store(m, 0x2_000_000, \"rw\", false);\n\
                  rounds: int;\n\
                  evt tally.|v: int|: rounds = v;\n\
                  proc Init() { Skip; }";
        let (f, f_foreign) = sources(fis, &[("a", fi)], &[("c/x.h", "void poke(int v);")]);
        let tast = resolved(&f, &f_foreign);
        let cx = project(&tast, &f_foreign);

        assert_eq!(cx.irq("a"), Some(5));
        assert_eq!(
            cx.mapping_ty("a", "store"),
            Some(&Ty::Prim(PrimitiveType::Byte))
        );
        assert_eq!(
            cx.var_ty("a", "rounds"),
            Some(&Ty::Prim(PrimitiveType::Int64))
        );
        assert_eq!(
            cx.event_sig("a", "tally"),
            Some(&[Ty::Prim(PrimitiveType::Int64)][..])
        );
        assert!(cx.program("a").unwrap().phi.contains_key("impl"));
        assert!(cx.program("nope").is_none());
    }

    #[test]
    fn phi_is_the_projection_of_the_imported_header() {
        let header = "#include <stdint.h>\n\
                      void put8(uint8_t x);\n\
                      int f(struct Slot s, const uint8_t *p, ...);\n\
                      void g(enum Kind k);          /* enum: lowers to its underlying int */\n\
                      static void h(void);          /* not exported: absent */";
        // `Slot` is a struct the program can see: `tast` resolves a foreign
        // struct parameter by name, and a signature naming an unknown one
        // is absent from Φ.
        let (f, f_foreign) = sources(
            "struct Slot { len: uint16; }\nProtectionDomain a(10);",
            &[("a", "import \"c/dbg.h\" as dbg;\nproc Init() { Skip; }")],
            &[("c/dbg.h", header)],
        );
        let tast = resolved(&f, &f_foreign);
        let cx = project(&tast, &f_foreign);
        let put8 = cx.foreign_ty("a", "dbg", "put8").expect("lowered");
        assert_eq!(put8.params, vec![Ty::Prim(PrimitiveType::UInt8)]);
        assert_eq!(put8.ret, None);
        assert!(!put8.variadic);

        let fun = cx.foreign_ty("a", "dbg", "f").expect("lowered");
        assert_eq!(
            fun.params,
            vec![
                Ty::Struct("Slot".to_owned()),
                Ty::Prim(PrimitiveType::Address)
            ]
        );
        assert_eq!(fun.ret, Some(Ty::Prim(PrimitiveType::Int32)));
        assert!(fun.variadic);

        // An enum lowers to its underlying integer type (`int` when the
        // enum is only forward-declared), as libclang resolves it.
        let g = cx.foreign_ty("a", "dbg", "g").expect("enum param lowers");
        assert_eq!(g.params, vec![Ty::Prim(PrimitiveType::Int32)]);
        assert!(
            cx.foreign_ty("a", "dbg", "h").is_none(),
            "static is not exported"
        );
        assert!(cx.foreign_ty("a", "nope", "put8").is_none());
    }

    #[test]
    fn pancake_exports_lower_to_words() {
        let (f, f_foreign) = sources(
            "ProtectionDomain a(10);",
            &[("a", "import \"io.pnk\" as io;\nproc Init() { Skip; }")],
            &[(
                "io.pnk",
                "export fun 1 tally(1 r) { return r + 1; }\nexport fun 1 poll() { return 0; }\n",
            )],
        );
        let tast = resolved(&f, &f_foreign);
        let cx = project(&tast, &f_foreign);
        let tally = cx.foreign_ty("a", "io", "tally").expect("lowered");
        assert_eq!(tally.params, vec![Ty::Prim(PrimitiveType::UInt64)]);
        assert_eq!(tally.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        assert!(!tally.variadic);
        let poll = cx.foreign_ty("a", "io", "poll").expect("lowered");
        assert!(poll.params.is_empty());
    }
}
