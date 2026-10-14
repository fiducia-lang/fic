//! The root of the typed AST and [`build`], which types `rast`'s bodies
//! over the [`Tcx`].
//!
//! [`Tast`] holds the bodies, every node typed, by the ids of the
//! declarations that define them; the declarations and their types are the
//! `tcx`'s. Any error fails the build, so on success every body was typed.

use serde::Serialize;

use crate::error::{Diagnostic, Diagnostics};
use crate::rast::{self, IdVec, Idx, ProgId};

use super::body;
use super::program::{self, EventBody, ProcBody, ProgramBodies, Variables};
use super::scope::{Scope, Site};
use super::tcx::{failed, Tcx};
use super::ty::Values;
use super::{Proc, Stmt};

/// The typed bodies: one [`ProgramBodies`] per program, by the program's
/// id.
#[derive(Debug, Clone, Serialize)]
pub struct Tast {
    /// Each program's bodies.
    pub programs: IdVec<ProgId, ProgramBodies>,
}

/// Type the bodies of the project `tcx` holds, taking them.
///
/// Returns the typed bodies and the warnings.
///
/// Every program's variables are typed first, then its bodies over them:
/// a reference checks its arguments against another body's parameters.
///
/// # Errors
///
/// A variable whose type does not lower; then an expression or statement
/// that does not type.
pub fn build(tcx: &Tcx, mut rast: rast::Rast) -> Result<(Tast, Diagnostics), Diagnostics> {
    let decls = &tcx.decls;
    let mut errors = Vec::new();
    let values = tcx.values();
    let vars: Vec<Option<Variables>> = decls
        .programs
        .iter()
        .zip(rast.programs.iter_mut())
        .map(|(p, b)| program::variables(tcx, p, b, &values, &mut errors))
        .collect();
    let warnings = Diagnostics::warnings(&mut errors);
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    let mut programs = IdVec::new();
    for ((i, vars), written) in vars.into_iter().enumerate().zip(rast.programs.iter()) {
        let id = ProgId::new(i);
        let vars = vars.expect("typed");
        body::binders(id, &vars, decls, &mut errors);
        if let Some(p) = typed(tcx, id, vars, written, &values, &mut errors) {
            programs.push(p);
        }
    }
    if !errors.is_empty() {
        return Err(failed(errors));
    }
    Ok((Tast { programs }, warnings))
}

/// Type one program's bodies over its variables, moving them in; `None`
/// when one does not type.
fn typed(
    tcx: &Tcx,
    id: ProgId,
    vars: Variables,
    written: &rast::ProgramBodies,
    values: &Values,
    errors: &mut Vec<Diagnostic>,
) -> Option<ProgramBodies> {
    let p = &tcx.decls.programs[id];
    let scope = |context: String, locals| Scope {
        decls: &tcx.decls,
        values,
        site: Site::Body {
            tcx,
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
    use crate::rast::{Idx, PdId};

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
        assert_eq!(tcx.programs.len(), 2);
        assert_eq!(
            tcx.decls.program(PdId::new(1)).map(|p| p.file.as_str()),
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
