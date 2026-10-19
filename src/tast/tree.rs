//! The root of the typed AST and [`build`], which types `rast`.
//!
//! [`Tast`] has `rast`'s shape, every node typed. Memory regions,
//! protection domains, entries and the composition type nothing and are
//! `rast`'s nodes, cloned. A declaration's id is its `rast` id:
//! any error fails the build, so on success every declaration was typed.

use std::collections::BTreeSet;

use serde::Serialize;

use crate::ast::{MemoryRegionDecl, ProtectionDomainDecl};
use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{
    self, ChanId, ConstId, Env, EventId, IdVec, Idx, MappingId, MrId, PdId, ProcId, ProgId,
    StructId,
};

use super::scope::{Scope, Site};
use super::system::Layouts;
use super::ty::Values;
use super::{body, program, system};
use super::{Channel, Comm, Const, Event, Expr, ExprKind, Proc, Program, Stmt, Struct};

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
    /// Every mapping, `rast`'s: each channel buffer at its two ends, then
    /// each program's own.
    pub mappings: IdVec<MappingId, rast::Mapping>,
}

impl Tast {
    /// The mappings whose `m.paddr` a body reads: the loader patches each
    /// one's physical address into its protection domain.
    #[must_use]
    pub fn paddr_reads(&self) -> BTreeSet<MappingId> {
        let mut out = BTreeSet::new();
        for program in self.programs.iter() {
            for evt in program.events.iter() {
                for stmt in &evt.body {
                    match stmt {
                        Stmt::Assign { rhs, .. } => paddrs_in(rhs, &mut out),
                        Stmt::Call(call) => call.args.iter().for_each(|a| paddrs_in(a, &mut out)),
                        Stmt::Decl(_) => {}
                    }
                }
            }
            for process in program.processes.iter() {
                paddrs_in_proc(&process.body, &mut out);
            }
        }
        out
    }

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
/// The declarations are typed first, and the bodies only once every
/// declaration has: a body's diagnostics follow the declarations' fixes.
///
/// # Errors
///
/// A const that does not fold or fit its declared type, a struct with no
/// fixed size, a declared type whose array length does not fold; then an
/// expression or statement that does not type.
pub fn build(env: &Env, mut rast: rast::Rast) -> Result<(Tast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let layouts = Layouts::system(env);
    let consts = system::consts(env, &layouts, &mut errors);
    let values: Values = consts.iter().map(|c| c.as_ref().map(|c| c.value)).collect();
    let structs = layouts.finish(&env.structs, &values, &env.file, &mut errors);
    let chans = system::channels(env, &values, &mut errors);
    let programs: Vec<Option<Program>> = env
        .programs
        .iter()
        .zip(rast.programs.iter_mut())
        .map(|(p, b)| program::build(env, p, b, &values, &structs, &chans, &mut errors))
        .collect();
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut tast = Tast {
        file: env.file.clone(),
        mrs: env.mrs.clone(),
        pds: env.pds.clone(),
        chans: complete(&chans),
        structs: complete(&structs),
        consts: complete(&consts),
        composition: env.composition.clone(),
        programs: programs.into_iter().map(|p| p.expect("built")).collect(),
        mappings: env.mappings.clone(),
    };
    let values: Values = tast.consts.iter().map(|c| Some(c.value)).collect();
    let (events, processes) = typed(&tast, env, &rast, &values, &mut errors);
    for (id, _) in tast.programs.iter_enumerated() {
        body::binders(id, &tast, env, &mut errors);
    }
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    for (program, event, body) in events {
        tast.programs[program].events[event].body = body;
    }
    for (program, process, body) in processes {
        tast.programs[program].processes[process].body = body;
    }
    Ok((tast, warnings))
}

fn paddrs_in(e: &Expr, out: &mut BTreeSet<MappingId>) {
    match &e.kind {
        ExprKind::Paddr(m) => {
            out.insert(*m);
        }
        ExprKind::Call(call) => call.args.iter().for_each(|a| paddrs_in(a, out)),
        ExprKind::Unary { operand, .. } | ExprKind::Cast { expr: operand, .. } => {
            paddrs_in(operand, out);
        }
        ExprKind::Field { base, .. } => paddrs_in(base, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            paddrs_in(lhs, out);
            paddrs_in(rhs, out);
        }
        ExprKind::Lit(_) | ExprKind::Var(_) | ExprKind::Vaddr(_) | ExprKind::Sizeof { .. } => {}
    }
}

fn paddrs_in_proc(p: &Proc, out: &mut BTreeSet<MappingId>) {
    match p {
        Proc::Prefix(evt, rest) => {
            if let Event::Comm(Comm::Send { expr, .. }) = evt {
                paddrs_in(expr, out);
            }
            paddrs_in_proc(rest, out);
        }
        Proc::Guard(guard, inner) => {
            paddrs_in(guard, out);
            paddrs_in_proc(inner, out);
        }
        Proc::Seq(parts) => parts.iter().for_each(|q| paddrs_in_proc(q, out)),
        Proc::Choice { branches, default } => {
            for b in branches {
                paddrs_in_proc(b, out);
            }
            if let Some(d) = default {
                paddrs_in_proc(d, out);
            }
        }
        Proc::Skip | Proc::Div | Proc::Ref { .. } | Proc::Decl(_) => {}
    }
}

/// The typed bodies: each event's statements, each process's term.
type Typed = (
    Vec<(ProgId, EventId, Vec<Stmt>)>,
    Vec<(ProgId, ProcId, Proc)>,
);

/// Type every body, over the typed declarations.
fn typed(
    tast: &Tast,
    env: &Env,
    rast: &rast::Rast,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Typed {
    let mut out = Vec::new();
    let mut terms = Vec::new();
    for (pid, program) in tast.programs.iter_enumerated() {
        let written = &rast.programs[pid];
        for (id, decl) in program.processes.iter_enumerated() {
            let context = format!("process '{}': ", decl.name);
            let cx = Scope {
                env,
                values,
                site: Site::Body {
                    tast,
                    program: pid,
                    locals: &decl.locals,
                },
                context: context.clone(),
                base: context,
            };
            if let Some(term) = body::process(&written.processes[id].body, &cx, errors) {
                terms.push((pid, id, term));
            }
        }
        for (eid, event) in program.events.iter_enumerated() {
            let cx = Scope {
                env,
                values,
                site: Site::Body {
                    tast,
                    program: pid,
                    locals: &event.locals,
                },
                context: format!("event '{}': ", event.name),
                base: format!("event '{}': ", event.name),
            };
            if let Some(body) = body::statements(&written.events[eid].body, &cx, errors) {
                out.push((pid, eid, body));
            }
        }
    }
    (out, terms)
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

/// Test support: the typed AST of inline sources with no imports read.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Tast, Diagnostics), Diagnostics> {
    let (env, rast, _) = crate::rast::tree::built(fis, programs)?;
    build(&env, rast)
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
    let (env, rast, _) = crate::rast::tree::built_with(fis, programs, &[(path, source)])?;
    build(&env, rast)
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
        assert_eq!(
            json["consts"][0]["value"],
            serde_json::json!({ "Int64": 1 })
        );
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
