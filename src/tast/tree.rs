//! The typed project and [`build`], which types it: [`TyEnv`], the typed
//! environment (every declaration with its type), and [`Bodies`], the typed
//! bodies.
//!
//! `build` takes the environment over: it types the declarations against
//! it, then each program's variables, then the bodies, and assembles the
//! `TyEnv` from the environment and the declarations' types, moving what
//! typing leaves as it is. A declaration's id is its `rast` id; any error
//! fails the build, so on success every declaration and body was typed.

use serde::Serialize;

use crate::ast::{MemoryRegionDecl, ProtectionDomainDecl};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::ForeignModule;
use crate::rast::{
    self, ChanId, ConstId, Env, IdVec, Idx, ImportId, Mapping, MappingId, ModuleId, MrId, PdId,
    Rast, StructId,
};

use super::program::{Body, EventBody, Import, ProcBody, VarTables};
use super::scope::{Scope, Site};
use super::system::Layouts;
use super::ty::Values;
use super::{body, program, system};
use super::{Channel, Const, Proc, Program, Stmt, Struct};

/// The typed AST: the typed environment and the typed bodies.
#[derive(Debug, Clone, Serialize)]
pub struct Tast {
    /// Every declaration, typed.
    pub tenv: TyEnv,
    /// Every program's body, typed.
    pub bodies: Bodies,
}

/// The typed environment: every declaration of the project, typed where
/// typing has something to say, the rest as `rast` resolved it.
#[derive(Debug, Clone, Serialize)]
pub struct TyEnv {
    /// The `.fis` file, for diagnostics.
    pub file: String,
    /// Memory regions, in source order.
    pub mrs: IdVec<MrId, MemoryRegionDecl>,
    /// Protection domains, in source order.
    pub pds: IdVec<PdId, ProtectionDomainDecl>,
    /// Channels, each with its payload type.
    pub chans: IdVec<ChanId, Channel>,
    /// System structs, laid out.
    pub structs: IdVec<StructId, Struct>,
    /// System consts, typed and folded.
    pub consts: IdVec<ConstId, Const>,
    /// The `System =` composition, if written.
    pub composition: Option<rast::Composition>,
    /// Each PD's IRQ channel id, for a PD with an IRQ. Deprecated, with
    /// `rast/ids.rs`: Microkit's, not the language's.
    pub irq_ids: IdVec<PdId, Option<u32>>,
    /// One program per protection domain, by its id, its declarations
    /// typed.
    pub programs: IdVec<PdId, Program>,
    /// Every mapping: each channel buffer at its two ends, then each
    /// program's own.
    pub mappings: IdVec<MappingId, Mapping>,
    /// Every imported file, read.
    pub modules: IdVec<ModuleId, ForeignModule>,
}

/// The typed bodies: one [`Body`] per program, by the program's
/// id.
pub type Bodies = IdVec<PdId, Body>;

/// The declarations' types, while the bodies are typed against them.
pub(super) struct Typed {
    pub consts: IdVec<ConstId, Const>,
    pub structs: IdVec<StructId, Struct>,
    pub chans: IdVec<ChanId, Channel>,
    pub programs: IdVec<PdId, Program>,
}

/// Type the resolved AST `rast`, taking it over.
///
/// Returns the typed AST and the warnings.
///
/// The declarations are typed first, then every program's variables, then
/// the bodies: a body's diagnostics follow the declarations' fixes, and a
/// reference checks its arguments against another body's parameters.
///
/// # Errors
///
/// A const that does not fold or fit its declared type, a struct with no
/// fixed size, a declared type whose array length does not fold; then a
/// variable whose type does not lower; then an expression or statement
/// that does not type.
pub fn build(rast: Rast) -> Result<(Tast, Diagnostics), Diagnostics> {
    let Rast {
        env,
        bodies: mut rast,
    } = rast;
    let mut errors = Vec::new();
    let layouts = Layouts::system(&env);
    let consts = system::consts(&env, &layouts, &mut errors);
    let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
    let structs = layouts.finish(&env.structs, &values, &env.file, &mut errors);
    let chans = system::channels(&env, &values, &mut errors);
    let programs: Vec<Option<Program>> = env
        .programs
        .iter_enumerated()
        .map(|(pd, p)| program::build(&env, pd, p, &values, &structs, &mut errors))
        .collect();
    let mut warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let typed = Typed {
        consts: complete(&consts),
        structs: complete(&structs),
        chans: complete(&chans),
        programs: programs.into_iter().map(|p| p.expect("built")).collect(),
    };
    let values: Values = typed.consts.iter().map(|c| Some(c.value)).collect();

    let tables: Vec<Option<VarTables>> = env
        .programs
        .iter_enumerated()
        .zip(rast.iter_mut())
        .map(|((pd, p), b)| program::variables(&env, pd, p, b, &values, &typed.chans, &mut errors))
        .collect();
    warnings.0.extend(Diagnostics::warnings(&mut errors).0);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut bodies = IdVec::new();
    for ((id, written), tables) in rast.into_iter_enumerated().zip(tables) {
        let tables = tables.expect("typed");
        let imports = program::imports(&env, &env.programs[id], &written);
        body::binders(id, &tables, &written, &env, &mut errors);
        let code = Code {
            tables,
            written,
            imports,
        };
        if let Some(p) = typed_body(&env, &typed, id, code, &values, &mut errors) {
            bodies.push(p);
        }
    }
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let tenv = TyEnv {
        file: env.file,
        mrs: env.mrs,
        pds: env.pds,
        chans: typed.chans,
        structs: typed.structs,
        consts: typed.consts,
        composition: env.composition,
        irq_ids: env.irq_ids,
        programs: typed.programs,
        mappings: env.mappings,
        modules: env.modules,
    };
    Ok((Tast { tenv, bodies }, warnings))
}

/// One program's code while it is typed: its variables, typed; its code
/// as resolved; its imports, with Φ.
struct Code {
    tables: VarTables,
    written: rast::Body,
    imports: IdVec<ImportId, Import>,
}

/// Type one program's body, moving its variables, signatures, imports and
/// entries in; `None` when one does not type.
fn typed_body(
    env: &Env,
    typed: &Typed,
    id: PdId,
    code: Code,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<Body> {
    let Code {
        tables,
        written,
        imports,
    } = code;
    let scope = |context: String, body_vars| Scope {
        env,
        values,
        site: Site::Body {
            typed,
            tables: &tables,
            pd: id,
            written: &written,
            imports: &imports,
            body_vars,
        },
        context: context.clone(),
        base: context,
    };
    let terms: Vec<Option<Proc>> = tables
        .processes
        .iter_enumerated()
        .map(|(q, body_vars)| {
            let w = &written.processes[q];
            let cx = scope(format!("process '{}': ", w.sig.name), body_vars);
            body::process(&w.body, &cx, errors)
        })
        .collect();
    let statements: Vec<Option<Vec<Stmt>>> = tables
        .events
        .iter_enumerated()
        .map(|(e, body_vars)| {
            let w = &written.events[e];
            let cx = scope(format!("event '{}': ", w.sig.name), body_vars);
            body::statements(&w.body, &cx, errors)
        })
        .collect();
    let rast::Body {
        events: written_events,
        processes: written_processes,
        entries,
        ..
    } = written;
    let processes = tables
        .processes
        .into_iter_enumerated()
        .map(|(_, t)| t)
        .zip(written_processes.into_iter_enumerated().map(|(_, w)| w))
        .zip(terms)
        .map(|((body_vars, w), body)| {
            Some(ProcBody {
                sig: w.sig,
                body_vars,
                body: body?,
            })
        })
        .collect::<Option<_>>()?;
    let events = tables
        .events
        .into_iter_enumerated()
        .map(|(_, t)| t)
        .zip(written_events.into_iter_enumerated().map(|(_, w)| w))
        .zip(statements)
        .map(|((body_vars, w), body)| {
            Some(EventBody {
                sig: w.sig,
                body_vars,
                body: body?,
            })
        })
        .collect::<Option<_>>()?;
    Some(Body {
        imports,
        events,
        processes,
        entries,
    })
}

/// The build's errors, with their sources loaded for rendering.
fn failed(errors: Vec<Diagnostic>) -> Diagnostics {
    let mut errors = Diagnostics(errors);
    errors.resolve_sources();
    errors
}

/// Every node of an arena that reported no error.
fn complete<I: Idx, T: Clone>(arena: &IdVec<I, Option<T>>) -> IdVec<I, T> {
    arena.iter().map(|n| n.clone().expect("built")).collect()
}

/// Test support: the typed environment and bodies of inline sources with
/// no imports read.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Tast, Diagnostics), Diagnostics> {
    let (env, bodies, _) = crate::rast::tree::built(fis, programs)?;
    build(Rast { env, bodies })
}

/// Test support: as [`built`], with `source` read as the imported file
/// `path` (`io.pnk` for Pancake, a `.h` for C through libclang).
#[cfg(test)]
pub(crate) fn built_with(
    fis: &str,
    programs: &[(&str, &str)],
    path: &str,
    source: &str,
) -> Result<(Tast, Diagnostics), Diagnostics> {
    let (env, bodies, _) = crate::rast::tree::built_with(fis, programs, &[(path, source)])?;
    build(Rast { env, bodies })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::error::Diagnostic;

    #[test]
    fn the_typed_environment_takes_the_declarations_over() {
        let (tast, warnings) = built(
            "struct S { a: byte; }\nconst N: int = 1;\nMemoryRegion mr(0x1000);
             ProtectionDomain a(1);\nProtectionDomain b(2);\nChan c = a --> b;\nSystem = a ||| b;",
            &[("a", "proc Init() { Skip; }"), ("b", "")],
        )
        .expect("builds");
        assert!(warnings.is_empty());
        assert_eq!(tast.tenv.file, "test.fis");
        assert_eq!(tast.tenv.mrs.len(), 1);
        assert_eq!(tast.tenv.pds.len(), 2);
        assert_eq!(tast.tenv.chans.len(), 1);
        assert_eq!(tast.tenv.structs.len(), 1);
        assert_eq!(tast.tenv.consts.len(), 1);
        assert_eq!(tast.tenv.composition.as_ref().map(|c| c.pds.len()), Some(2));
        assert_eq!(tast.tenv.programs.len(), 2);
        assert_eq!(tast.bodies.len(), 2);
        assert_eq!(tast.tenv.pds[PdId::new(1)].fi, Path::new("b.fi"));
        // Serialises, as `--emit=tast` needs.
        let json = serde_json::to_value(&tast.tenv).expect("serialises");
        assert_eq!(
            json["consts"][0]["value"],
            serde_json::json!({ "Int64": 1 })
        );
        assert_eq!(json["structs"][0]["size"], 1);
    }

    #[test]
    fn every_declaration_error_is_reported_before_the_build_fails() {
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
