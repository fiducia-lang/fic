//! The environment, typed: [`TyEnv`], the declarations typing changes
//! ([`Const`], [`Struct`], [`Channel`], [`Program`] with its [`Import`]s
//! and [`Global`]s), and [`build`], which types the project. The typed
//! bodies are [`Tast`] (`body.rs`).
//!
//! `build` takes `rast`'s environment over: it types the declarations
//! against it (`system.rs` the `.fis`'s, `program.rs` each program's),
//! then each program's variables, then the bodies, and assembles the
//! `TyEnv` from the environment and the declarations' types, moving what
//! typing leaves as it is. A declaration's id is its `rast` id; any error
//! fails the build, so on success every declaration and body was typed.

use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{ChannelKind, MemoryRegionDecl, ProtectionDomainDecl};
use crate::base::{
    Buffer, ChanId, ChannelEnd, Composition, ConstId, Endpoint, Entry, EventDecl, EventId,
    GlobalId, IdVec, Idx, ImportId, LocalStructId, Mapping, MappingId, ModuleId, MrId, PdId,
    ProcId, ProcessDecl, StructId,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::{ForeignLang, ForeignModule};
use crate::rast::{self, Env};
use crate::ty::value::ConstValue;

use super::body::{EventBody, ProcBody, ProgramBodies};
use super::program::Variables;
use super::scope::{Scope, Site};
use super::system::Layouts;
use super::ty::{FnSig, Ty, Values};
use super::{body, program, system};
use super::{Proc, Stmt, Tast};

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
    pub composition: Option<Composition>,
    /// Each PD's IRQ channel id, for a PD with an IRQ. Deprecated, with
    /// `rast/mkids.rs`: Microkit's, not the language's.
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

/// A channel between two protection domains.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    /// Its name.
    pub name: String,
    /// Synchrony and direction.
    pub kind: ChannelKind,
    /// The sending end.
    pub sender: ChannelEnd,
    /// The receiving end.
    pub receiver: ChannelEnd,
    /// `Σ(c)`: what is sent and received; a `byte` (`uint8`) when no
    /// payload is declared.
    pub payload: Ty,
    /// The shared buffer: its region and its two mappings.
    pub buffer: Option<Buffer>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

impl Channel {
    /// The end protection domain `pd` holds, if it holds one.
    #[must_use]
    pub fn end(&self, pd: PdId) -> Option<(Endpoint, ChannelEnd)> {
        if self.sender.pd == pd {
            Some((Endpoint::Sender, self.sender))
        } else if self.receiver.pd == pd {
            Some((Endpoint::Receiver, self.receiver))
        } else {
            None
        }
    }
}

/// A struct, system or program-local, laid out.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Packed size in bytes.
    pub size: u64,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A struct field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// Byte offset in the struct.
    pub offset: u64,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A system const, folded.
#[derive(Debug, Clone, Serialize)]
pub struct Const {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: Ty,
    /// Its value.
    pub value: ConstValue,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A `.fi` program's declarations, typed: the implementation of one
/// protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// Imports, in source order, each with Φ.
    pub imports: IdVec<ImportId, Import>,
    /// Program-local structs, laid out.
    pub structs: IdVec<LocalStructId, Struct>,
    /// Global variables, typed.
    pub globals: IdVec<GlobalId, Global>,
    /// Events' signatures, as written; their bodies are [`EventBody`]s.
    pub events: IdVec<EventId, EventDecl>,
    /// Processes' signatures, as written; their bodies are [`ProcBody`]s.
    pub processes: IdVec<ProcId, ProcessDecl>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<Entry>,
}

/// `import "file" as alias;`, with the signatures of the file's functions.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    /// The alias calls are written through.
    pub alias: String,
    /// The language, from the extension.
    pub lang: ForeignLang,
    /// Whether a C import is a header (separate driver) rather than a file
    /// inlined into the unit.
    pub header: bool,
    /// The path as written, relative to the project.
    pub path: PathBuf,
    /// The file it loaded.
    pub module: ModuleId,
    /// Φ: one entry per function of the file, in its order: its
    /// signature, or why fic cannot express it.
    pub phi: Vec<Result<FnSig, String>>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A global variable.
#[derive(Debug, Clone, Serialize)]
pub struct Global {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// The declarations' types, while the bodies are typed against them.
pub(super) struct Typed {
    pub consts: IdVec<ConstId, Const>,
    pub structs: IdVec<StructId, Struct>,
    pub chans: IdVec<ChanId, Channel>,
    pub programs: IdVec<PdId, Program>,
}

/// Type the project `env` declares and the bodies `rast` holds, taking
/// both over.
///
/// Returns the typed environment, the typed bodies and the warnings.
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
pub fn build(env: Env, mut rast: rast::Rast) -> Result<(TyEnv, Tast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let layouts = Layouts::system(&env);
    let consts = system::type_consts(&env, &layouts, &mut errors);
    let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
    let structs = layouts.lay_out(&env.structs, &values, &env.file, &mut errors);
    let chans = system::type_channels(&env, &values, &mut errors);
    let programs: Vec<Option<Program>> = env
        .programs
        .iter_enumerated()
        .map(|(pd, p)| program::type_program(&env, pd, p, &values, &structs, &mut errors))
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

    let vars: Vec<Option<Variables>> = env
        .programs
        .iter_enumerated()
        .zip(rast.programs.iter_mut())
        .map(|((pd, p), b)| program::variables(&env, pd, p, b, &values, &typed.chans, &mut errors))
        .collect();
    warnings.0.extend(Diagnostics::warnings(&mut errors).0);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut bodies = IdVec::new();
    for ((i, vars), written) in vars.into_iter().enumerate().zip(rast.programs.iter()) {
        let id = PdId::new(i);
        let vars = vars.expect("typed");
        body::binders(id, &vars, &env, &mut errors);
        if let Some(p) = typed_bodies(&env, &typed, id, vars, written, &values, &mut errors) {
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
    Ok((tenv, Tast { programs: bodies }, warnings))
}

/// Type one program's bodies over its variables, moving them in; `None`
/// when one does not type.
fn typed_bodies(
    env: &Env,
    typed: &Typed,
    id: PdId,
    vars: Variables,
    written: &rast::ProgramBodies,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<ProgramBodies> {
    let p = &env.programs[id];
    let scope = |context: String, locals| Scope {
        env,
        values,
        site: Site::Body {
            typed,
            vars: &vars,
            program: id,
            locals,
        },
        context: context.clone(),
        base: context,
    };
    let terms: Vec<Option<Proc>> = vars
        .processes
        .iter_enumerated()
        .map(|(q, locals)| {
            let cx = scope(format!("process '{}': ", p.processes[q].name), locals);
            body::process(&written.processes[q].body, &cx, errors)
        })
        .collect();
    let statements: Vec<Option<Vec<Stmt>>> = vars
        .events
        .iter_enumerated()
        .map(|(e, locals)| {
            let cx = scope(format!("event '{}': ", p.events[e].name), locals);
            body::statements(&written.events[e].body, &cx, errors)
        })
        .collect();
    let processes = vars
        .processes
        .into_iter_enumerated()
        .zip(terms)
        .map(|((_, locals), body)| {
            Some(ProcBody {
                locals,
                body: body?,
            })
        })
        .collect::<Option<_>>()?;
    let events = vars
        .events
        .into_iter_enumerated()
        .zip(statements)
        .map(|((_, locals), body)| {
            Some(EventBody {
                locals,
                body: body?,
            })
        })
        .collect::<Option<_>>()?;
    Some(ProgramBodies { events, processes })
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
) -> Result<(TyEnv, Tast, Diagnostics), Diagnostics> {
    let (env, rast, _) = crate::rast::env::built(fis, programs)?;
    build(env, rast)
}

/// Test support: as [`built`], with `source` read as the imported file
/// `path` (`io.pnk` for Pancake, a `.h` for C through libclang).
#[cfg(test)]
pub(crate) fn built_with(
    fis: &str,
    programs: &[(&str, &str)],
    path: &str,
    source: &str,
) -> Result<(TyEnv, Tast, Diagnostics), Diagnostics> {
    let (env, rast, _) = crate::rast::env::built_with(fis, programs, &[(path, source)])?;
    build(env, rast)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::error::Diagnostic;

    #[test]
    fn the_typed_environment_takes_the_declarations_over() {
        let (tenv, tast, warnings) = built(
            "struct S { a: byte; }\nconst N: int = 1;\nMemoryRegion mr(0x1000);
             ProtectionDomain a(1);\nProtectionDomain b(2);\nChan c = a --> b;\nSystem = a ||| b;",
            &[("a", "proc Init() { Skip; }"), ("b", "")],
        )
        .expect("builds");
        assert!(warnings.is_empty());
        assert_eq!(tenv.file, "test.fis");
        assert_eq!(tenv.mrs.len(), 1);
        assert_eq!(tenv.pds.len(), 2);
        assert_eq!(tenv.chans.len(), 1);
        assert_eq!(tenv.structs.len(), 1);
        assert_eq!(tenv.consts.len(), 1);
        assert_eq!(tenv.composition.as_ref().map(|c| c.pds.len()), Some(2));
        assert_eq!(tenv.programs.len(), 2);
        assert_eq!(tast.programs.len(), 2);
        assert_eq!(tenv.pds[PdId::new(1)].fi, Path::new("b.fi"));
        // Serialises, as `--emit=tast` needs.
        let json = serde_json::to_value(&tenv).expect("serialises");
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
