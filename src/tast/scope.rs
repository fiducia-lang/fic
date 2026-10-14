//! Where an expression or a body is typed: its variables, its program,
//! the project, and the prefix every diagnostic gets. A `.fis` constant
//! is typed at a [`Site::System`], over the constants typed before it; a
//! body at a [`Site::Body`], over the typed declarations.

use std::ops::Range;

use crate::error::Diagnostic;
use crate::rast::{self, Callee, ConstId, Decls, IdVec, LocalId, ProgId, StructRef, VarRef};
use crate::ty::value::ConstValue;

use super::body::Local;
use super::program::ProgramTypes;
use super::system::{Folded, Layouts};
use super::tcx::{StructView, Tcx};
use super::ty::{FnSig, Ty, TyNames, Values};
use super::{Program, Tast};

/// Where an expression is typed: the site, the project, and what every
/// diagnostic is prefixed with.
#[derive(Clone)]
pub(super) struct Scope<'a> {
    /// The project as resolved, for the names its ids denote.
    pub decls: &'a Decls,
    /// The consts' values, for `sizeof` and array lengths.
    pub values: &'a Values,
    /// What is being typed.
    pub site: Site<'a>,
    /// What every diagnostic is prefixed with: `event 'e': `, then the
    /// site, `assignment to 'x': `.
    pub context: String,
    /// The body's own prefix, `event 'e': `, which a nested site restarts
    /// from.
    pub base: String,
}

/// What a scope types.
#[derive(Clone, Copy)]
pub(super) enum Site<'a> {
    /// A `.fis` constant: the constants typed so far, and the structs.
    System {
        /// The constants, in declaration order; `None` past this one.
        consts: &'a IdVec<ConstId, Option<Folded>>,
        /// The structs, laid out on demand.
        layouts: &'a Layouts<'a>,
    },
    /// A body of a program, every declaration typed.
    Body {
        /// The context.
        tcx: &'a Tcx,
        /// The programs' typed declarations.
        tast: &'a Tast,
        /// The program the body is in.
        program: ProgId,
        /// The body's variables.
        locals: &'a IdVec<LocalId, Local>,
    },
}

impl<'a> Scope<'a> {
    /// The scope with `site` added to the prefix: `assignment to 'x': `.
    pub(super) fn at(&self, site: &str) -> Scope<'a> {
        Scope {
            context: format!("{}{site}", self.context),
            ..self.clone()
        }
    }

    /// The program of a body site.
    ///
    /// # Panics
    ///
    /// At a system site: a constant is in no program.
    pub(super) fn program(&self) -> &'a Program {
        match self.site {
            Site::Body { tast, program, .. } => &tast.programs[program],
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The declarations of a body site's program.
    ///
    /// # Panics
    ///
    /// At a system site: a constant is in no program.
    pub(super) fn decls(&self) -> &'a rast::Program {
        match self.site {
            Site::Body { program, .. } => &self.decls.programs[program],
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The types of a body site's program's declarations.
    ///
    /// # Panics
    ///
    /// At a system site: a constant is in no program.
    pub(super) fn types(&self) -> &'a ProgramTypes {
        match self.site {
            Site::Body { tcx, program, .. } => &tcx.programs[program],
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The context of a body site.
    ///
    /// # Panics
    ///
    /// At a system site: the context is not built yet.
    pub(super) fn tcx(&self) -> &'a Tcx {
        match self.site {
            Site::Body { tcx, .. } => tcx,
            Site::System { .. } => panic!("a constant is typed before the context is built"),
        }
    }

    pub(super) fn names(&self) -> TyNames<'a> {
        TyNames {
            decls: self.decls,
            program: match self.site {
                Site::Body { program, .. } => Some(&self.decls.programs[program]),
                Site::System { .. } => None,
            },
        }
    }

    pub(super) fn show(&self, ty: &Ty) -> String {
        ty.display(self.names())
    }

    pub(super) fn fail(&self, errors: &mut Vec<Diagnostic>, message: &str, span: &Range<usize>) {
        let file = match self.site {
            Site::Body { .. } => &self.decls().file,
            Site::System { .. } => &self.decls.file,
        };
        errors.push(Diagnostic::at(
            format!("{}{message}", self.context),
            span.clone(),
            file.clone(),
        ));
    }

    /// The type of a body's variable.
    ///
    /// # Panics
    ///
    /// At a system site: a constant names no variable.
    pub(super) fn var_ty(&self, var: VarRef) -> &'a Ty {
        self.var(var).expect("a body's variable is typed")
    }

    /// The type of a variable.
    ///
    /// # Errors
    ///
    /// At a system site, a constant not yet typed (declared after this
    /// one, or failed), or a variable, which has no value at compile time.
    pub(super) fn var(&self, var: VarRef) -> Result<&'a Ty, String> {
        match (self.site, var) {
            (Site::Body { locals, .. }, VarRef::Local(id)) => Ok(&locals[id].ty),
            (Site::Body { .. }, VarRef::Global(id)) => Ok(&self.types().globals[id]),
            (Site::Body { tcx, .. }, VarRef::Const(id)) => Ok(&tcx.consts[id].ty),
            (Site::System { consts, .. }, VarRef::Const(id)) => consts
                .get(id)
                .and_then(Option::as_ref)
                .map(|c| &c.ty)
                .ok_or_else(|| {
                    format!(
                        "'{}' is not a declared constant (constants may only \
                         reference constants declared before them)",
                        self.decls.consts[id].name
                    )
                }),
            (Site::System { .. }, _) => Err("a variable has no value at compile time".to_owned()),
        }
    }

    /// The name of a variable.
    pub(super) fn var_name(&self, var: VarRef) -> &'a str {
        match (self.site, var) {
            (Site::Body { locals, .. }, VarRef::Local(id)) => &locals[id].name,
            (Site::Body { .. }, VarRef::Global(id)) => &self.decls().globals[id].name,
            (_, VarRef::Const(id)) => &self.decls.consts[id].name,
            (Site::System { .. }, _) => "a variable",
        }
    }

    /// A constant's folded value, once it has one.
    pub(super) fn const_value(&self, id: ConstId) -> Option<ConstValue> {
        match self.site {
            Site::Body { tcx, .. } => Some(tcx.consts[id].value),
            Site::System { consts, .. } => consts.get(id)?.as_ref().map(|c| c.value),
        }
    }

    /// The struct `r` names, laid out.
    ///
    /// # Errors
    ///
    /// At a system site: a constant has no struct value.
    pub(super) fn struct_of(&self, r: StructRef) -> Result<StructView<'a>, String> {
        match (self.site, r) {
            (Site::Body { tcx, .. }, StructRef::System(id)) => Ok(tcx.structure(id)),
            (Site::Body { tcx, program, .. }, StructRef::Local(id)) => Ok(StructView {
                decl: &tcx.decls.programs[program].structs[id],
                layout: &self.types().structs[id],
            }),
            (Site::System { .. }, _) => Err("a constant has no struct value".to_owned()),
        }
    }

    /// The size of struct `r`, for `sizeof`.
    ///
    /// # Errors
    ///
    /// A struct with no fixed size.
    pub(super) fn struct_size(&self, r: StructRef) -> Result<u64, String> {
        match self.site {
            Site::Body { .. } => self.struct_of(r).map(|s| s.size()),
            Site::System { layouts, .. } => layouts.size(r, self.values),
        }
    }

    /// Φ's entry for a call: its signature, or why fic cannot express it.
    /// Every call resolves to a read function (`rast`), and a constant
    /// cannot call, so this is a body's.
    pub(super) fn signature(&self, callee: &Callee) -> &'a Result<FnSig, String> {
        &self.types().phi[callee.import][callee.function.index as usize]
    }

    /// `alias.f`, as a diagnostic names a call.
    pub(super) fn callee_name(&self, callee: &Callee) -> String {
        match self.site {
            Site::Body { .. } => {
                let alias = &self.decls().imports[callee.import].alias;
                let function =
                    &self.decls.modules[callee.function.module].ffi[callee.function.index as usize];
                format!("{alias}.{}", function.name)
            }
            // A constant cannot call: `rast` resolves no callee for one.
            Site::System { .. } => "a call".to_owned(),
        }
    }
}
