//! Typing-context construction and well-formedness — the pass over the
//! `ty::context` data.
//!
//! Two closed functions, deliberately separate (rustc's `collect` vs
//! `wfcheck`; `CompCert`'s `build_composite_env` vs the
//! `composite_env_consistent` predicate it is proved to satisfy):
//!
//! - [`build`] *lowers* every declared type in the symbol table to a fic
//!   type and produces the [`TypingContext`]. It fails only when a declared
//!   type cannot be lowered (an array length naming an undeclared, non-
//!   integer or negative constant).
//! - [`check_wf`] is a *predicate* over the built context and the table:
//!   the declaration-level premises of the channel rules that no other pass
//!   enforces — `p₁ ≠ p₂` for every channel, `p₁.pri < p₂.pri` for a sync
//!   channel (seL4 protected procedure calls go low-to-high), and payload
//!   admissibility τ ∈ 𝒮 ∪ 𝒫 (a struct or scalar, never an array).
//!
//! Reference existence is `pass::resolve`'s, the mapping *Disj* invariant
//! is `pass::materialize`'s, information flow is `pass::typecheck`'s; none
//! is duplicated here. Runs after `pass::const_eval` (array lengths need
//! folded constants) and before any judgement over bodies.

use std::collections::HashMap;

use crate::ast::{ChannelKind, ForeignFn, ForeignType, PrimitiveType};
use crate::error::{Diagnostic, Diagnostics};
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;
use crate::ty::context::TypingContext;
use crate::ty::{FnTy, Ty};

/// Build the typing context from the project's declarations.
///
/// # Errors
///
/// One diagnostic per declared type that does not lower: a channel payload,
/// variable or event carrier whose array length names an undeclared,
/// non-integer or negative constant.
pub fn build<'s>(
    table: &SymbolTable<'s>,
    consts: &ConstEnv,
) -> Result<TypingContext<'s>, Diagnostics> {
    let mut errors: Vec<Diagnostic> = Vec::new();
    let mut cx = TypingContext::new();
    let byte = || Ty::Prim(PrimitiveType::Byte);

    // Σ — channels and IRQs.
    let system = table.system();
    let fis = &system.ast().filename;
    for ch in system.chans.iter() {
        let ty = match ch.buffer.as_ref().and_then(|b| b.payload.as_ref()) {
            None => byte(), // bare notification / unannotated buffer
            Some(surface) => match Ty::from_surface(surface, &consts.const_values) {
                Ok(ty) => ty,
                Err(msg) => {
                    errors.push(Diagnostic::at(
                        format!("channel '{}': {msg}", ch.name),
                        ch.span.clone(),
                        fis.clone(),
                    ));
                    byte()
                }
            },
        };
        cx.system_mut().chans.insert(&ch.name, ty);
    }
    for pd in system.pds.iter() {
        if let Some(irq) = pd.irq {
            cx.system_mut().irqs.insert(&pd.name, irq);
        }
    }

    // Per-program: Σ mappings, Γ, event signatures, Φ.
    for (pd_name, scope) in table.programs() {
        let program = scope.program();
        let file = &program.ast().filename;

        for m in program.mappings.iter() {
            // No surface element annotation yet → the paper's default.
            cx.system_mut()
                .mappings
                .entry(pd_name)
                .or_default()
                .insert(&m.name, byte());
        }

        let types = cx.program_mut(pd_name);
        for v in program.vars.iter() {
            match Ty::from_surface(&v.type_name, &consts.const_values) {
                Ok(ty) => {
                    types.gamma.insert(&v.var_name, ty);
                }
                Err(msg) => errors.push(Diagnostic::at(
                    format!("variable '{}': {msg}", v.var_name),
                    v.span.clone(),
                    file.clone(),
                )),
            }
        }
        for ev in program.events.iter() {
            let mut sig = Vec::with_capacity(ev.carriers.len());
            for (surface, carrier) in &ev.carriers {
                match Ty::from_surface(surface, &consts.const_values) {
                    Ok(ty) => sig.push(ty),
                    Err(msg) => errors.push(Diagnostic::at(
                        format!("event '{}', carrier '{carrier}': {msg}", ev.name),
                        ev.span.clone(),
                        file.clone(),
                    )),
                }
            }
            types.events.insert(&ev.name, sig);
        }
        for import in program.imports.iter() {
            let alias = import.alias();
            let Some(foreign) = scope.foreign_scope(alias) else {
                continue; // file not read — main::parse reported that
            };
            let fns = if foreign.complete() {
                foreign
                    .fns
                    .iter()
                    .filter_map(|f| lower_foreign(f).map(|ty| (f.name.as_str(), ty)))
                    .collect()
            } else {
                HashMap::default()
            };
            types.phi.insert(alias, fns);
        }
    }

    Diagnostics::finish(errors, cx)
}

/// `Φ(alias.f)` from a foreign declaration; `None` when any parameter or
/// the return type has no fic representation (the function is then
/// untypeable and absent from Φ).
fn lower_foreign(f: &ForeignFn) -> Option<FnTy> {
    let params = f
        .params
        .iter()
        .map(|p| Ty::from_foreign(&p.ty).ok())
        .collect::<Option<Vec<Ty>>>()?;
    let ret = match &f.ret {
        ForeignType::Void => None,
        other => Some(Ty::from_foreign(other).ok()?),
    };
    Some(FnTy {
        params,
        ret,
        variadic: f.variadic,
    })
}

/// The declaration-level premises of the channel rules.
///
/// # Errors
///
/// - `p₁ ≠ p₂`: a channel whose sender and receiver are the same PD.
/// - T-SyncChan: a sync channel whose sender does not have strictly lower
///   priority than its receiver (endpoints that do not resolve are skipped —
///   `resolve` reports those).
/// - τ ∈ 𝒮 ∪ 𝒫: a channel whose element type is an array.
pub fn check_wf(cx: &TypingContext<'_>, table: &SymbolTable<'_>) -> Result<(), Diagnostics> {
    let mut errors: Vec<Diagnostic> = Vec::new();
    let system = table.system();
    let fis = &system.ast().filename;

    for ch in system.chans.iter() {
        if ch.sender == ch.receiver {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': sender and receiver are both '{}' — a channel connects two distinct protection domains",
                    ch.name, ch.sender
                ),
                ch.receiver_offset..ch.receiver_offset + ch.receiver.len(),
                fis.clone(),
            ));
        }
        if ch.kind == ChannelKind::SyncUni {
            if let (Some(s), Some(r)) = (system.pds.get(&ch.sender), system.pds.get(&ch.receiver)) {
                if s.priority >= r.priority {
                    errors.push(Diagnostic::at(
                        format!(
                            "sync channel '{}': sender '{}' (priority {}) must have strictly lower priority than receiver '{}' (priority {}) — seL4 protected procedure calls go low-to-high",
                            ch.name, s.name, s.priority, r.name, r.priority
                        ),
                        ch.sender_offset..ch.sender_offset + ch.sender.len(),
                        fis.clone(),
                    ));
                }
            }
        }
        if let Some(Ty::Array { .. } | Ty::AddrIn(_)) = cx.chan_ty(&ch.name) {
            errors.push(Diagnostic::at(
                format!(
                    "channel '{}': payload must be a struct or fixed-width scalar (τ ∈ 𝒮 ∪ 𝒫), not an array",
                    ch.name
                ),
                ch.span.clone(),
                fis.clone(),
            ));
        }
    }

    Diagnostics::finish(errors, ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{
        ArraySize, ChannelBuffer, Fiducia, ForeignLang, ForeignModules, PdProgram, Type,
    };
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::const_eval::eval as eval_consts;
    use crate::pass::symtab::build as build_symtab;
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
            modules.insert(
                parse_foreign(src, Path::new(path), PathBuf::from(path), ForeignLang::C)
                    .expect("libclang must be installed to run these tests"),
            );
        }
        (Fiducia { system, programs }, modules)
    }

    /// `symtab` → `const_eval` → `build` → `check_wf`, as `front_end` runs them.
    fn context<'s>(
        f: &'s Fiducia,
        foreign: &'s ForeignModules,
    ) -> Result<TypingContext<'s>, String> {
        let table = build_symtab(f, foreign).map_err(|d| d.to_string())?;
        let consts = eval_consts(&table).map_err(|d| d.to_string())?;
        let cx = build(&table, &consts).map_err(|d| d.to_string())?;
        check_wf(&cx, &table).map_err(|d| d.to_string())?;
        Ok(cx)
    }

    #[test]
    fn sync_channel_requires_lower_sender_priority() {
        let (bad, bad_foreign) = project(
            "ProtectionDomain hi(200);\nProtectionDomain lo(10);\nSync Chan c = hi --> lo;",
            &[],
            &[],
        );
        let err = context(&bad, &bad_foreign).unwrap_err();
        assert!(err.contains("strictly lower priority"), "got: {err}");

        let (ok, ok_foreign) = project(
            "ProtectionDomain hi(200);\nProtectionDomain lo(10);\nSync Chan c = lo --> hi;",
            &[],
            &[],
        );
        assert!(context(&ok, &ok_foreign).is_ok());
    }

    #[test]
    fn channel_endpoints_must_differ() {
        let (f, f_foreign) = project("ProtectionDomain a(10);\nChan c = a <-> a;", &[], &[]);
        let err = context(&f, &f_foreign).unwrap_err();
        assert!(err.contains("distinct protection domains"), "got: {err}");
    }

    #[test]
    fn array_payload_is_inadmissible() {
        let (mut f, f_foreign) = project(
            "MemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\nChan c = a --> b via ring;",
            &[],
            &[],
        );
        // The surface grammar has no array-payload spelling; force one to
        // exercise the τ ∈ 𝒮 ∪ 𝒫 premise directly.
        f.system.channels[0].buffer = Some(ChannelBuffer {
            region: "ring".to_owned(),
            payload: Some(Type::Array {
                elem: Box::new(Type::Primitive(PrimitiveType::Byte)),
                size: ArraySize::Lit(4),
            }),
        });
        let err = context(&f, &f_foreign).unwrap_err();
        assert!(err.contains("not an array"), "got: {err}");
    }

    #[test]
    fn chan_ty_defaults_and_struct_payloads() {
        let (f, f_foreign) = project(
            "struct Slot { len: uint32; addr: uint64; }\nMemoryRegion ring(0x1000);\nProtectionDomain a(10);\nProtectionDomain b(20);\nChan bare = a --> b;\nChan typed = a --> b via ring<Slot>;",
            &[],
            &[],
        );
        let cx = context(&f, &f_foreign).expect("context");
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
        let cx = context(&f, &f_foreign).expect("context");

        assert_eq!(cx.irq("a"), Some(5));
        assert_eq!(
            cx.mapping_ty("a", "store"),
            Some(&Ty::Prim(PrimitiveType::Byte))
        );
        assert_eq!(
            cx.var_ty("a", "rounds"),
            Some(&Ty::Prim(PrimitiveType::Int))
        );
        assert_eq!(
            cx.event_sig("a", "tally"),
            Some(&[Ty::Prim(PrimitiveType::Int)][..])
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
        let cx = context(&f, &f_foreign).expect("context");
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
        // enum is only forward-declared) — libclang resolves it, the old
        // scanner couldn't (#351).
        let g = cx.foreign_ty("a", "dbg", "g").expect("enum param lowers");
        assert_eq!(g.params, vec![Ty::Prim(PrimitiveType::Int32)]);
        assert!(
            cx.foreign_ty("a", "dbg", "h").is_none(),
            "static is not exported"
        );
        assert!(cx.foreign_ty("a", "nope", "put8").is_none());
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
            )
            .expect("libclang must be installed to run these tests"),
        );
        let cx = context(&f, &f_foreign).expect("context");
        let phi = &cx.program("a").unwrap().phi;
        assert!(phi.contains_key("drv"));
        assert!(phi["drv"].is_empty());
    }

    #[test]
    fn unlowerable_declared_type_is_reported_at_the_declaration() {
        let (f, f_foreign) = project(
            "ProtectionDomain a(10);",
            &[("a", "buf: byte[NOPE];\nproc Init() { Skip; }")],
            &[],
        );
        let err = context(&f, &f_foreign).unwrap_err();
        assert!(err.contains("variable 'buf'"), "got: {err}");
        assert!(err.contains("NOPE"), "got: {err}");
    }
}
