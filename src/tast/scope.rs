//! Where an expression or a body is typed: its variables, its program,
//! the project, and the prefix every diagnostic gets. A `.fis` constant
//! is typed at a [`Site::System`], over the constants typed before it; a
//! body at a [`Site::Body`], over the typed declarations.

use std::ops::Range;
use std::path::Path;

use crate::error::Diagnostic;
use crate::rast::{
    self, BodyVarId, Callee, ConstId, Env, IdVec, ImportId, PdId, StructRef, VarRef,
};
use crate::ty::value::ConstValue;

use super::body::BodyVar;
use super::program::VarTables;
use super::system::{Const, Layouts, Struct};
use super::tree::Typed;
use super::ty::{FnSig, Ty, TyNames, Values};
use super::{Import, Program};

/// Where an expression is typed: the site, the project, and what every
/// diagnostic is prefixed with.
#[derive(Clone)]
pub(super) struct Scope<'a> {
    /// The project as resolved, for the names its ids denote.
    pub env: &'a Env,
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
        consts: &'a IdVec<ConstId, Option<Const>>,
        /// The structs, laid out on demand.
        layouts: &'a Layouts<'a>,
    },
    /// A body of a program, every declaration typed.
    Body {
        /// The declarations' types.
        typed: &'a Typed,
        /// Every body's variables, typed.
        tables: &'a VarTables,
        /// The program the body is in.
        pd: PdId,
        /// The program's code as resolved: its signatures, read while
        /// its bodies are typed.
        written: &'a rast::Body,
        /// The program's imports, with Φ.
        imports: &'a IdVec<ImportId, Import>,
        /// The body's variables.
        body_vars: &'a IdVec<BodyVarId, BodyVar>,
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
            Site::Body { typed, pd, .. } => &typed.programs[pd],
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The resolved code of a body site's program: its signatures.
    ///
    /// # Panics
    ///
    /// At a system site: a constant is in no program.
    pub(super) fn written(&self) -> &'a rast::Body {
        match self.site {
            Site::Body { written, .. } => written,
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The imports of a body site's program, with Φ.
    fn imports(&self) -> &'a IdVec<ImportId, Import> {
        match self.site {
            Site::Body { imports, .. } => imports,
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The protection domain of a body site's program.
    pub(super) fn pd(&self) -> PdId {
        match self.site {
            Site::Body { pd, .. } => pd,
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The project of a body site.
    /// The variables of a body site's program.
    ///
    /// # Panics
    ///
    /// At a system site: a constant is in no program.
    pub(super) fn tables(&self) -> &'a VarTables {
        match self.site {
            Site::Body { tables, .. } => tables,
            Site::System { .. } => panic!("a constant is in no program"),
        }
    }

    /// The declarations' types, at a body site.
    ///
    /// # Panics
    ///
    /// At a system site: the declarations are not typed yet.
    pub(super) fn typed(&self) -> &'a Typed {
        match self.site {
            Site::Body { typed, .. } => typed,
            Site::System { .. } => panic!("a constant is typed before the declarations"),
        }
    }

    pub(super) fn names(&self) -> TyNames<'a> {
        TyNames {
            env: self.env,
            program: match self.site {
                Site::Body { pd, .. } => Some(&self.env.programs[pd]),
                Site::System { .. } => None,
            },
        }
    }

    pub(super) fn show(&self, ty: &Ty) -> String {
        ty.display(self.names())
    }

    pub(super) fn fail(&self, errors: &mut Vec<Diagnostic>, message: &str, span: &Range<usize>) {
        let file: &Path = match self.site {
            Site::Body { .. } => &self.env.pds[self.pd()].fi,
            Site::System { .. } => Path::new(&self.env.file),
        };
        errors.push(Diagnostic::at(
            format!("{}{message}", self.context),
            span.clone(),
            file,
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
            (Site::Body { body_vars, .. }, VarRef::Body(id)) => Ok(&body_vars[id].ty),
            (Site::Body { .. }, VarRef::Local(id)) => Ok(&self.program().locals[id].ty),
            (Site::Body { typed, .. }, VarRef::Const(id)) => Ok(&typed.consts[id].ty),
            (Site::System { consts, .. }, VarRef::Const(id)) => consts
                .get(id)
                .and_then(Option::as_ref)
                .map(|c| &c.ty)
                .ok_or_else(|| {
                    format!(
                        "'{}' is not a declared constant (constants may only \
                         reference constants declared before them)",
                        self.env.consts[id].name
                    )
                }),
            (Site::System { .. }, _) => Err("a variable has no value at compile time".to_owned()),
        }
    }

    /// The name of a variable.
    pub(super) fn var_name(&self, var: VarRef) -> &'a str {
        match (self.site, var) {
            (Site::Body { body_vars, .. }, VarRef::Body(id)) => &body_vars[id].name,
            (Site::Body { .. }, VarRef::Local(id)) => &self.program().locals[id].name,
            (_, VarRef::Const(id)) => &self.env.consts[id].name,
            (Site::System { .. }, _) => "a variable",
        }
    }

    /// A constant's folded value, once it has one.
    pub(super) fn const_value(&self, id: ConstId) -> Option<ConstValue> {
        match self.site {
            Site::Body { typed, .. } => Some(typed.consts[id].value),
            Site::System { consts, .. } => consts.get(id)?.as_ref().map(|c| c.value),
        }
    }

    /// The struct `r` names, laid out.
    ///
    /// # Errors
    ///
    /// At a system site: a constant has no struct value.
    pub(super) fn struct_of(&self, r: StructRef) -> Result<&'a Struct, String> {
        match (self.site, r) {
            (Site::Body { typed, .. }, StructRef::System(id)) => Ok(&typed.structs[id]),
            (Site::Body { .. }, StructRef::Local(id)) => Ok(&self.program().structs[id]),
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
            Site::Body { .. } => self.struct_of(r).map(|s| s.size),
            Site::System { layouts, .. } => layouts.size(r, self.values),
        }
    }

    /// Φ's entry for a call: its signature, or why fic cannot express it.
    /// Every call resolves to a read function (`rast`), and a constant
    /// cannot call, so this is a body's.
    pub(super) fn signature(&self, callee: &Callee) -> &'a Result<FnSig, String> {
        &self.imports()[callee.import].phi[callee.function.index as usize]
    }

    /// `alias.f`, as a diagnostic names a call.
    pub(super) fn callee_name(&self, callee: &Callee) -> String {
        match self.site {
            Site::Body { .. } => {
                let alias = &self.imports()[callee.import].alias;
                let function =
                    &self.env.modules[callee.function.module].ffi[callee.function.index as usize];
                format!("{alias}.{}", function.name)
            }
            // A constant cannot call: `rast` resolves no callee for one.
            Site::System { .. } => "a call".to_owned(),
        }
    }
}
