//! The typed AST, [`Tast`], and its environment, [`TyEnv`]: the
//! declarations typing changes ([`Channel`], [`Struct`] and its
//! [`Field`]s, [`Const`], [`LocalVar`]), and [`build`], which types the
//! project. The typed bodies are [`Bodies`]
//! (`program.rs`).
//!
//! `build` takes the environment over: it types the declarations against
//! it (`system.rs` the `.fis`'s, `program.rs` each program's), then each program's variables, then the bodies, and assembles the
//! `TyEnv` from the environment and the declarations' types, moving what
//! typing leaves as it is. A declaration's id is its `rast` id; any error
//! fails the build, so on success every declaration and body was typed.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{ChannelKind, MemoryRegionDecl, ProtectionDomainDecl};
use crate::base::{
    Buffer, ChanId, ChannelEnd, Composition, ConstId, Endpoint, FfnId, IdVec, Idx, LocalVarId,
    Mapping, MappingId, MrId, PdId, StructId,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{self, Env, Rast};
use crate::ty::value::ConstValue;

use super::program::{Bodies, Body, EventBody, ProcBody, VarTables};
use super::scope::{Scope, Site};
use super::system::Layouts;
use super::ty::{FfnSig, Ty, Values};
use super::{body, program, system};
use super::{Proc, Stmt};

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
    pub composition: Option<Composition>,
    /// Each PD's IRQ channel id, for a PD with an IRQ. Deprecated, with
    /// `rast/mkids.rs`: Microkit's, not the language's.
    pub irq_ids: IdVec<PdId, Option<u32>>,
    /// Each program's local variables, typed, by its protection domain:
    /// its PD's state.
    pub locals: IdVec<PdId, LocalVars>,
    /// Every mapping: each channel buffer at its two ends, then each
    /// program's own.
    pub mappings: IdVec<MappingId, Mapping>,
    /// Every foreign function some program calls, typed.
    pub ffis: IdVec<FfnId, ForeignFn>,
    /// Which conveyor each channel is a queue of, once
    /// [`check_conveyors`](crate::wfcheck::check_conveyors) has read the
    /// belt and conveyor declarations; empty until then.
    pub conveyors: Conveyors,
}

/// The conveyors of a system: for each queue, the conveyor it belongs to.
/// A channel in none is an ordinary channel.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Conveyors {
    /// Each conveyor's name, by its index.
    pub names: Vec<String>,
    /// The conveyor of each queue, by the channel's index.
    queue: BTreeMap<usize, usize>,
}

impl Conveyors {
    /// The conveyors named `names`, with `queues` the channels of each.
    #[must_use]
    pub fn new(names: Vec<String>, queues: impl IntoIterator<Item = (ChanId, usize)>) -> Self {
        Self {
            names,
            queue: queues.into_iter().map(|(c, v)| (c.index(), v)).collect(),
        }
    }

    /// The conveyor `chan` is a queue of, if it is one.
    #[must_use]
    pub fn of(&self, chan: ChanId) -> Option<usize> {
        self.queue.get(&chan.index()).copied()
    }
}

/// A foreign function a program calls, its signature in fic's types. The
/// store says where it is
/// ([`ForeignModules::function`](crate::foreign::ForeignModules::function)).
#[derive(Debug, Clone, Serialize)]
pub struct ForeignFn {
    /// The symbol name.
    pub name: String,
    /// Its signature.
    pub sig: FfnSig,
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
    /// `Σ(c)`: what is sent and received, its buffer's type; `None` for an
    /// unbuffered channel, which carries no value.
    pub payload: Option<Ty>,
    /// The shared buffer: its region and its two mappings.
    pub buffer: Option<Buffer>,
    /// The declared capacity, folded; `None`: as many slots as fit.
    pub capacity: Option<u64>,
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

/// A struct, laid out.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Packed, `@attr(packed)`: no padding.
    pub packed: bool,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Size in bytes, C's: padding included, unless packed.
    pub size: u64,
    /// Alignment in bytes: its largest field's, or 1 when packed.
    pub align: u64,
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

/// A local variable: the program's, its PD's state.
#[derive(Debug, Clone, Serialize)]
pub struct LocalVar {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A program's local variables, in source order.
pub type LocalVars = IdVec<LocalVarId, LocalVar>;

/// The declarations' types, while the bodies are typed against them.
pub(super) struct Typed {
    pub consts: IdVec<ConstId, Const>,
    pub structs: IdVec<StructId, Struct>,
    pub chans: IdVec<ChanId, Channel>,
    pub locals: IdVec<PdId, LocalVars>,
    pub ffis: IdVec<FfnId, ForeignFn>,
}

/// Type the resolved AST `rast` on its data layer typed by [`build_data`],
/// taking both over.
///
/// Returns the typed AST and the warnings.
///
/// The system ([`build_system`]), then every program ([`build_programs`]),
/// each stage reporting its faults before the next starts: a body's
/// diagnostics follow the declarations' fixes, and a reference checks its
/// arguments against another body's parameters.
///
/// # Errors
///
/// As [`build_system`], then [`build_programs`].
pub fn build(rast: Rast, tenv: TyEnv) -> Result<(Tast, Diagnostics), Diagnostics> {
    let (system, mut warnings) = build_system(&rast.env, tenv)?;
    let (tast, more) = build_programs(rast, system)?;
    warnings.0.extend(more.0);
    Ok((tast, warnings))
}

/// Type the data layer of `env`, [`build`]'s first stage: its consts folded,
/// its structs laid out, in a typed environment with no system or program
/// yet (what the headers are written from). Returns it and its warnings.
///
/// # Errors
///
/// A const that does not fold or fit its declared type, a struct with no
/// fixed size, a declared type whose array length does not fold.
pub fn build_data(env: &Env) -> Result<(TyEnv, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let layouts = Layouts::new(env);
    let consts = system::type_consts(env, &layouts, &mut errors);
    let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
    let structs = layouts.lay_out(&values, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let tenv = TyEnv {
        file: env.file.clone(),
        mrs: IdVec::new(),
        pds: IdVec::new(),
        chans: IdVec::new(),
        structs: complete(&structs),
        consts: complete(&consts),
        composition: None,
        irq_ids: IdVec::new(),
        locals: IdVec::new(),
        mappings: IdVec::new(),
        ffis: IdVec::new(),
        conveyors: Conveyors::default(),
    };
    Ok((tenv, warnings))
}

/// Type the system of `env` on its data layer, typed by [`build_data`]:
/// [`build`]'s second stage, each channel's payload.
///
/// # Errors
///
/// A channel payload whose type does not lower.
pub fn build_system(env: &Env, mut tenv: TyEnv) -> Result<(TyEnv, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let values: Values = tenv.consts.iter().map(|c| Some(c.value)).collect();
    let chans = system::type_channels(env, &values, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    tenv.chans = complete(&chans);
    Ok((tenv, warnings))
}

/// Type `rast`'s programs on its system typed by [`build_system`], taking
/// both over: [`build`]'s last stage, every program's variables, then the
/// bodies.
///
/// # Errors
///
/// A variable whose type does not lower; then an expression or statement
/// that does not type.
pub fn build_programs(rast: Rast, data: TyEnv) -> Result<(Tast, Diagnostics), Diagnostics> {
    let Rast {
        env,
        bodies: mut rast,
    } = rast;
    let mut errors = Vec::new();
    let values: Values = data.consts.iter().map(|c| Some(c.value)).collect();
    let locals: Vec<Option<LocalVars>> = env
        .locals
        .iter_enumerated()
        .map(|(pd, _)| program::type_locals(&env, pd, &values, &mut errors))
        .collect();
    let mut warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let typed = Typed {
        consts: data.consts,
        structs: data.structs,
        chans: data.chans,
        locals: locals.into_iter().map(|l| l.expect("typed")).collect(),
        ffis: program::type_ffis(&env, &values),
    };
    let values: Values = typed.consts.iter().map(|c| Some(c.value)).collect();

    let tables: Vec<Option<VarTables>> = rast
        .iter_enumerated_mut()
        .map(|(pd, b)| program::variables(&env, pd, b, &values, &typed.chans, &mut errors))
        .collect();
    warnings.0.extend(Diagnostics::warnings(&mut errors).0);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut bodies = IdVec::new();
    for ((id, written), tables) in rast.into_iter_enumerated().zip(tables) {
        let tables = tables.expect("typed");
        body::binders(id, &tables, &written, &env, &mut errors);
        let code = Code { tables, written };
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
        locals: typed.locals,
        mappings: env.mappings,
        ffis: typed.ffis,
        conveyors: Conveyors::default(),
    };
    Ok((Tast { tenv, bodies }, warnings))
}

/// One program's code while it is typed: its variables, typed, and its
/// code as resolved.
struct Code {
    tables: VarTables,
    written: rast::Body,
}

/// Type one program's body, moving its variables, signatures and
/// entries in; `None` when one does not type.
fn typed_body(
    env: &Env,
    typed: &Typed,
    id: PdId,
    code: Code,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<Body> {
    let Code { tables, written } = code;
    let scope = |context: String, body_vars| Scope {
        env,
        values,
        site: Site::Body {
            typed,
            tables: &tables,
            pd: id,
            written: &written,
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
    use crate::rast::env::built;

    let (rast, _) = built(fis, programs)?;
    let (tenv, _) = build_data(&rast.env)?;
    build(rast, tenv)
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
    use crate::rast::env::{ast_of, store};

    let rawast = ast_of(fis, programs);
    let mut foreign = store(&rawast, &[(path, source)]);
    let (env, _) = rast::build_data(&rawast)?;
    let (tenv, _) = build_data(&env)?;
    build(rast::build(&rawast, env, &mut foreign)?.0, tenv)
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
        assert_eq!(tast.tenv.locals.len(), 2);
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

    /// Every fault in the data layer is reported together,
    /// and stops the build before a program's variables are typed on them;
    /// those are reported once they type.
    #[test]
    fn every_data_layer_error_is_reported_before_the_build_fails() {
        let err = built(
            "const A: int = B;\nconst B: int = 2;\nstruct S { n: int; }\nProtectionDomain a(1);",
            &[("a", "x: byte[A];")],
        )
        .expect_err("rejected");
        let messages: Vec<&str> = err.0.iter().map(Diagnostic::message).collect();
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages[0].starts_with("constant 'A':"), "{messages:?}");
        assert!(messages[1].starts_with("struct 'S':"), "{messages:?}");
        let err = built(
            "const A: bool = true;\nProtectionDomain a(1);",
            &[("a", "x: byte[A];")],
        )
        .expect_err("rejected");
        let messages: Vec<&str> = err.0.iter().map(Diagnostic::message).collect();
        assert!(messages[0].starts_with("variable 'x':"), "{messages:?}");
    }
}
