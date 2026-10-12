//! Where an expression or a body is typed: its variables, its program,
//! the project, and the prefix every diagnostic gets.

use std::ops::Range;

use crate::error::Diagnostic;
use crate::foreign::ForeignModules;
use crate::rast::{Callee, IdVec, LocalId, ProgId, ProgramView, Rast, StructRef, VarRef};

use super::body::Local;
use super::system::Struct;
use super::ty::{FnSig, Ty, TyNames, Values};
use super::{Program, Tast};

/// Where an expression is typed: the body's variables, its program, the
/// project, and what every diagnostic is prefixed with.
#[derive(Clone)]
pub(super) struct Scope<'a> {
    /// The project, its declarations typed.
    pub tast: &'a Tast,
    /// The project as resolved, for the names its ids denote.
    pub rast: &'a Rast,
    /// The modules `rast` was built against.
    pub foreign: &'a ForeignModules,
    /// The consts' values, for `sizeof`.
    pub values: &'a Values,
    /// The program the body is in.
    pub program: ProgId,
    /// The body's variables.
    pub locals: &'a IdVec<LocalId, Local>,
    /// What every diagnostic is prefixed with: `event 'e': `, then the
    /// site, `assignment to 'x': `.
    pub context: String,
    /// The body's own prefix, `event 'e': `, which a nested site restarts
    /// from.
    pub base: String,
}

impl<'a> Scope<'a> {
    /// The scope with `site` added to the prefix: `assignment to 'x': `.
    pub(super) fn at(&self, site: &str) -> Scope<'a> {
        Scope {
            context: format!("{}{site}", self.context),
            ..self.clone()
        }
    }

    pub(super) fn program(&self) -> &'a Program {
        &self.tast.programs[self.program]
    }

    pub(super) fn names(&self) -> TyNames<'a> {
        TyNames {
            rast: self.rast,
            program: Some(&self.rast.programs[self.program]),
        }
    }

    pub(super) fn show(&self, ty: &Ty) -> String {
        ty.display(self.names())
    }

    pub(super) fn fail(&self, errors: &mut Vec<Diagnostic>, message: &str, span: &Range<usize>) {
        errors.push(Diagnostic::at(
            format!("{}{message}", self.context),
            span.clone(),
            self.program().file.clone(),
        ));
    }

    /// The type of a variable.
    pub(super) fn var_ty(&self, var: VarRef) -> &'a Ty {
        match var {
            VarRef::Local(id) => &self.locals[id].ty,
            VarRef::Global(id) => &self.program().globals[id].ty,
            VarRef::Const(id) => &self.tast.consts[id].ty,
        }
    }

    /// The name of a variable.
    pub(super) fn var_name(&self, var: VarRef) -> &'a str {
        match var {
            VarRef::Local(id) => &self.locals[id].name,
            VarRef::Global(id) => &self.program().globals[id].name,
            VarRef::Const(id) => &self.tast.consts[id].name,
        }
    }

    pub(super) fn struct_of(&self, r: StructRef) -> &'a Struct {
        match r {
            StructRef::System(id) => &self.tast.structs[id],
            StructRef::Local(id) => &self.program().structs[id],
        }
    }

    /// Φ's entry for a call, if the function has one.
    pub(super) fn signature(&self, callee: &Callee) -> Option<&'a FnSig> {
        match callee {
            Callee::Foreign { import, function } => self.program().imports[*import]
                .phi
                .get(function.index as usize)?
                .as_ref(),
            Callee::Unread { .. } => None,
        }
    }

    /// `alias.f`, as a diagnostic names a call.
    pub(super) fn callee_name(&self, callee: &Callee) -> String {
        let view = ProgramView {
            rast: self.rast,
            program: &self.rast.programs[self.program],
            foreign: self.foreign,
        };
        let (alias, name) = view.callee(callee);
        format!("{alias}.{name}")
    }
}
