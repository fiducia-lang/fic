//! The root of the typed AST and [`build`], which types each program's
//! declarations and bodies over the [`Tcx`].
//!
//! [`Tast`] holds the programs, every node typed; the `.fis` declarations
//! and their types are the `tcx`'s. A declaration's id is its `rast` id:
//! any error fails the build, so on success every declaration was typed.

use serde::Serialize;

use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{self, EventId, IdVec, PdId, ProcId, ProgId};

use super::body;
use super::program;
use super::scope::{Scope, Site};
use super::tcx::{failed, Tcx};
use super::ty::Values;
use super::{Proc, Program, Stmt};

/// The typed programs.
#[derive(Debug, Clone, Serialize)]
pub struct Tast {
    /// One program per `.fi`, in file-discovery order.
    pub programs: IdVec<ProgId, Program>,
}

impl Tast {
    /// The program implementing `pd`, if it has one.
    #[must_use]
    pub fn program(&self, pd: PdId) -> Option<&Program> {
        self.programs.iter().find(|p| p.pd == pd)
    }
}

/// Type each program of the project `tcx` holds, taking its bodies.
///
/// Returns the tree and its warnings.
///
/// The declarations are typed first, and the bodies only once every
/// declaration has: a body's diagnostics follow the declarations' fixes.
///
/// # Errors
///
/// A local struct with no fixed size, a declared type that does not
/// lower; then an expression or statement that does not type.
pub fn build(tcx: &Tcx, mut rast: rast::Rast) -> Result<(Tast, Diagnostics), Diagnostics> {
    let decls = &tcx.decls;
    let mut errors = Vec::new();
    let values = tcx.values();
    let programs: Vec<Option<Program>> = decls
        .programs
        .iter()
        .zip(rast.programs.iter_mut())
        .map(|(p, b)| program::build(tcx, p, b, &values, &mut errors))
        .collect();
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut tast = Tast {
        programs: programs.into_iter().map(|p| p.expect("built")).collect(),
    };
    let (events, processes) = typed(tcx, &tast, &rast, &values, &mut errors);
    for (id, _) in tast.programs.iter_enumerated() {
        body::binders(id, &tast, decls, &mut errors);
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

/// The typed bodies: each event's statements, each process's term.
type Typed = (
    Vec<(ProgId, EventId, Vec<Stmt>)>,
    Vec<(ProgId, ProcId, Proc)>,
);

/// Type every body, over the typed declarations.
fn typed(
    tcx: &Tcx,
    tast: &Tast,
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
                decls: &tcx.decls,
                values,
                site: Site::Body {
                    tcx,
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
                decls: &tcx.decls,
                values,
                site: Site::Body {
                    tcx,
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

/// Test support: the context and typed programs of inline sources with
/// no imports read.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Tcx, Tast, Diagnostics), Diagnostics> {
    let (decls, rast, _) = crate::rast::tree::built(fis, programs)?;
    typed_with(decls, rast)
}

/// Test support: `rast` and its bodies typed.
#[cfg(test)]
fn typed_with(
    decls: rast::Decls,
    rast: rast::Rast,
) -> Result<(Tcx, Tast, Diagnostics), Diagnostics> {
    let (tcx, _) = Tcx::build(decls)?;
    let (tast, warnings) = build(&tcx, rast)?;
    Ok((tcx, tast, warnings))
}

/// Test support: as [`built`], with `source` read as the imported file
/// `path` (`io.pnk` for Pancake, a `.h` for C through libclang).
#[cfg(test)]
pub(crate) fn built_with(
    fis: &str,
    programs: &[(&str, &str)],
    path: &str,
    source: &str,
) -> Result<(Tcx, Tast, Diagnostics), Diagnostics> {
    let (decls, rast, _) = crate::rast::tree::built_with(fis, programs, &[(path, source)])?;
    typed_with(decls, rast)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Diagnostic;
    use crate::rast::Idx;

    #[test]
    fn the_tcx_owns_the_declarations_and_their_types() {
        let (tcx, tast, warnings) = built(
            "struct S { a: byte; }\nconst N: int = 1;\nMemoryRegion mr(0x1000);
             ProtectionDomain a(1);\nProtectionDomain b(2);\nChan c = a --> b;\nSystem = a ||| b;",
            &[("a", "proc Init() { Skip; }"), ("b", "")],
        )
        .expect("builds");
        assert!(warnings.is_empty());
        assert_eq!(tcx.decls.file, "test.fis");
        // One entry per declaration, by its id.
        assert_eq!(tcx.structs.len(), tcx.decls.structs.len());
        assert_eq!(tcx.consts.len(), tcx.decls.consts.len());
        assert_eq!(tcx.payloads.len(), tcx.decls.chans.len());
        assert_eq!(tast.programs.len(), 2);
        assert_eq!(
            tast.program(PdId::new(1)).map(|p| p.file.as_str()),
            Some("b.fi")
        );
        // Serialises, as `--emit=tast` needs.
        let json = serde_json::to_value(&tcx).expect("serialises");
        assert_eq!(
            json["consts"][0]["value"],
            serde_json::json!({ "Int64": 1 })
        );
        assert_eq!(json["structs"][0]["size"], 1);
    }

    #[test]
    fn every_system_error_is_reported_before_the_build_fails() {
        let err = built(
            "const A: int = B;\nconst B: int = 2;\nstruct S { n: int; }\nProtectionDomain a(1);",
            &[("a", "x: byte[A];")],
        )
        .expect_err("rejected");
        let messages: Vec<&str> = err.0.iter().map(Diagnostic::message).collect();
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(messages[0].starts_with("constant 'A':"), "{messages:?}");
        assert!(messages[1].starts_with("struct 'S':"), "{messages:?}");
    }
}
