//! Typing-context construction: [`build`] lowers every declared type in
//! `rast` and produces the [`TypingContext`]. It fails only when a
//! declared type cannot be lowered (an array length naming a non-integer
//! or negative constant); foreign signatures lower through `ty::foreign`.
//! It checks nothing else — declaration checks that need no types are
//! `rast`'s. Runs after `pass::const_eval` (array lengths need folded
//! constants), before any judgement over bodies.

use std::collections::HashMap;

use crate::ast::PrimitiveType;
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::ForeignModules;
use crate::pass::const_eval::ConstEnv;
use crate::rast::Rast;
use crate::ty::context::TypingContext;
use crate::ty::foreign::lowering;
use crate::ty::Ty;

/// Build the typing context from the project's declarations.
///
/// # Errors
///
/// One diagnostic per declared type that does not lower: a channel payload,
/// variable or event carrier whose array length names a non-integer or
/// negative constant.
pub fn build(
    rast: &Rast,
    foreign: &ForeignModules,
    consts: &ConstEnv,
) -> Result<TypingContext, Diagnostics> {
    let mut errors: Vec<Diagnostic> = Vec::new();
    let mut cx = TypingContext::new();
    let byte = || Ty::Prim(PrimitiveType::Byte);

    // Σ — channels and IRQs.
    for ch in rast.chans.iter() {
        let ty = match ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
            None => byte(), // bare notification / unannotated buffer
            Some(payload) => {
                match Ty::from_surface(&rast.written(payload, None), &consts.const_values) {
                    Ok(ty) => ty,
                    Err(msg) => {
                        errors.push(Diagnostic::at(
                            format!("channel '{}': {msg}", ch.name),
                            ch.span.clone(),
                            rast.file.clone(),
                        ));
                        byte()
                    }
                }
            }
        };
        cx.system_mut().chans.insert(ch.name.clone(), ty);
    }
    for pd in rast.pds.iter() {
        if let Some(irq) = pd.irq {
            cx.system_mut().irqs.insert(pd.name.clone(), irq);
        }
    }

    // Per-program: Σ mappings, Γ, event signatures, Φ.
    for program in rast.programs.iter() {
        let pd_name = rast.pds[program.pd].name.as_str();
        let file = &program.file;
        let lower = |ty| Ty::from_surface(&rast.written(ty, Some(program)), &consts.const_values);

        for m in program.mappings.iter() {
            // No surface element annotation yet → the paper's default.
            cx.system_mut()
                .mappings
                .entry(pd_name.to_owned())
                .or_default()
                .insert(m.name.clone(), byte());
        }

        let types = cx.program_mut(pd_name);
        for v in program.globals.iter() {
            match lower(&v.ty) {
                Ok(ty) => {
                    types.gamma.insert(v.name.clone(), ty);
                }
                Err(msg) => errors.push(Diagnostic::at(
                    format!("variable '{}': {msg}", v.name),
                    v.span.clone(),
                    file.clone(),
                )),
            }
        }
        for evt in program.events.iter() {
            let mut sig = Vec::with_capacity(evt.carriers.len());
            for &carrier in &evt.carriers {
                let local = &evt.locals[carrier];
                let ty = local
                    .ty
                    .as_ref()
                    .expect("a carrier is declared with its type");
                match lower(ty) {
                    Ok(ty) => sig.push(ty),
                    Err(msg) => errors.push(Diagnostic::at(
                        format!("event '{}', carrier '{}': {msg}", evt.name, local.name),
                        evt.span.clone(),
                        file.clone(),
                    )),
                }
            }
            types.events.insert(evt.name.clone(), sig);
        }
        for import in program.imports.iter() {
            let Some(module) = foreign.get(&rast.modules[import.module]) else {
                continue; // file not read — `load` reported that
            };
            let ffi = if module.complete {
                let lower = lowering(module.lang);
                module
                    .ffi
                    .iter()
                    .filter_map(|f| lower.fn_ty(f).map(|ty| (f.name.clone(), ty)))
                    .collect()
            } else {
                HashMap::default()
            };
            types.phi.insert(import.alias.clone(), ffi);
        }
    }

    Diagnostics::finish(errors, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::const_eval::eval as eval_consts;
    use crate::rast::{build as build_rast, Rast};
    use std::path::{Path, PathBuf};

    /// A project from inline sources plus its loaded C modules, imports
    /// resolved as written (the driver's normalisation is the identity here).
    fn project(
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

    /// The resolved AST of a project these tests expect to resolve.
    fn resolved(f: &Fiducia, foreign: &ForeignModules) -> Rast {
        build_rast(f, foreign).expect("resolves").0
    }

    /// `const_eval` → `build` over `rast`, as `front_end` runs them.
    fn context(
        rast: &Rast,
        f: &Fiducia,
        foreign: &ForeignModules,
    ) -> Result<TypingContext, String> {
        let consts = eval_consts(rast, f).map_err(|d| d.to_string())?;
        build(rast, foreign, &consts).map_err(|d| d.to_string())
    }

    #[test]
    fn chan_ty_defaults_and_struct_payloads() {
        let (f, f_foreign) = project(
            "struct Slot { len: uint32; addr: uint64; }\nMemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\nChan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
            &[],
            &[],
        );
        let rast = resolved(&f, &f_foreign);
        let cx = context(&rast, &f, &f_foreign).expect("context");
        assert_eq!(cx.chan_ty("bare"), Some(&Ty::Prim(PrimitiveType::Byte)));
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
        let (f, f_foreign) = project(fis, &[("a", fi)], &[("c/x.h", "void poke(int v);")]);
        let rast = resolved(&f, &f_foreign);
        let cx = context(&rast, &f, &f_foreign).expect("context");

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
        let (f, f_foreign) = project(
            "ProtectionDomain a(10);",
            &[("a", "import \"c/dbg.h\" as dbg;\nproc Init() { Skip; }")],
            &[("c/dbg.h", header)],
        );
        let rast = resolved(&f, &f_foreign);
        let cx = context(&rast, &f, &f_foreign).expect("context");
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
        let (f, f_foreign) = project(
            "ProtectionDomain a(10);",
            &[("a", "import \"io.pnk\" as io;\nproc Init() { Skip; }")],
            &[(
                "io.pnk",
                "export fun 1 tally(1 r) { return r + 1; }\nexport fun 1 poll() { return 0; }\n",
            )],
        );
        let rast = resolved(&f, &f_foreign);
        let cx = context(&rast, &f, &f_foreign).expect("context");
        let tally = cx.foreign_ty("a", "io", "tally").expect("lowered");
        assert_eq!(tally.params, vec![Ty::Prim(PrimitiveType::UInt64)]);
        assert_eq!(tally.ret, Some(Ty::Prim(PrimitiveType::UInt64)));
        assert!(!tally.variadic);
        let poll = cx.foreign_ty("a", "io", "poll").expect("lowered");
        assert!(poll.params.is_empty());
    }

    #[test]
    fn unread_language_gives_an_empty_phi_entry() {
        let (f, mut f_foreign) = project(
            "ProtectionDomain a(10);",
            &[("a", "import \"drv.rs\" as drv;\nproc Init() { Skip; }")],
            &[],
        );
        f_foreign.insert(
            parse_foreign(
                "",
                Path::new("drv.rs"),
                PathBuf::from("drv.rs"),
                ForeignLang::Rust,
                &[],
            )
            .expect("the Rust reader never fails"),
        );
        let rast = resolved(&f, &f_foreign);
        let cx = context(&rast, &f, &f_foreign).expect("context");
        let phi = &cx.program("a").unwrap().phi;
        assert!(phi.contains_key("drv"));
        assert!(phi["drv"].is_empty());
    }

    #[test]
    fn unlowerable_declared_type_is_reported_at_the_declaration() {
        let (f, f_foreign) = project(
            "const NOPE: bool = true;\nProtectionDomain a(10);",
            &[("a", "buf: byte[NOPE];\nproc Init() { Skip; }")],
            &[],
        );
        let rast = resolved(&f, &f_foreign);
        let err = context(&rast, &f, &f_foreign).unwrap_err();
        assert!(err.contains("variable 'buf'"), "got: {err}");
        assert!(err.contains("NOPE"), "got: {err}");
    }
}
