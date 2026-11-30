//! What a name in a body denotes: the body's frames, innermost first,
//! then the program's locals, then the system's consts (`BodyScope`);
//! and the program's and system's declarations a body can name
//! (`Outer`). The scope rules themselves are `body.rs`'s walk.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};

use crate::ast::Type;
use crate::base::{
    BodyVarId, ChanId, EventId, FfnId, IdVec, LocalVarId, MappingId, ModuleId, ProcId, TypeRef,
    VarRef,
};
use crate::foreign::{ForeignFnRef, ForeignModules};
use crate::ty::foreign::signature;

use super::env::{type_ref, Names};
use super::expr::Scope;
use super::ForeignFn;

/// The foreign functions called so far, each once, by `FfnId`: its
/// signature, for `Env.ffis`, and where it is, for the store's `ffis`.
pub(super) struct Called {
    pub sigs: IdVec<FfnId, ForeignFn>,
    pub at: IdVec<FfnId, ForeignFnRef>,
}

/// What a body's names can denote beyond its own frames: the program's
/// declarations and the system's.
pub(super) struct Outer<'a, 's> {
    pub names: &'a Names<'s>,
    pub file: &'a str,
    pub locals: HashMap<&'s str, LocalVarId>,
    pub mappings: HashMap<&'s str, MappingId>,
    pub events: HashMap<&'s str, EventId>,
    pub processes: HashMap<&'s str, ProcId>,
    /// Each process's parameter count, and each event's carrier count.
    pub arity: (IdVec<ProcId, usize>, IdVec<EventId, usize>),
    /// Each import alias, to the file it names.
    pub aliases: HashMap<&'s str, ModuleId>,
    pub foreign: &'a ForeignModules,
    /// The foreign functions called so far, each once.
    pub called: &'a RefCell<Called>,
    /// Each process variable's name, to the process declaring it: the hint
    /// when an event names one.
    pub process_vars: HashMap<String, String>,
    /// The mappings whose `.paddr` a body of the program reads.
    pub paddr_reads: RefCell<BTreeSet<MappingId>>,
}

/// A body's names at one point of the walk: the frames in scope, inside
/// the program and the system.
pub(super) struct BodyScope<'w, 'a, 's> {
    pub outer: &'w Outer<'a, 's>,
    /// `process 'P': ` or `event 'e': `.
    pub context: String,
    pub event: bool,
    /// Each variable in scope, innermost last.
    pub frames: Vec<(String, BodyVarId)>,
}

impl Scope for BodyScope<'_, '_, '_> {
    fn var(&self, name: &str) -> Option<VarRef> {
        if let Some((_, id)) = self.frames.iter().rev().find(|(n, _)| n == name) {
            return Some(VarRef::Body(*id));
        }
        if let Some(&g) = self.outer.locals.get(name) {
            return Some(VarRef::Local(g));
        }
        self.outer.names.consts.get(name).map(|&c| VarRef::Const(c))
    }

    fn mapping(&self, name: &str) -> Option<MappingId> {
        self.outer.mappings.get(name).copied()
    }

    fn chan(&self, name: &str) -> Option<ChanId> {
        self.outer.names.chans.get(name).copied()
    }

    fn paddr_read(&self, m: MappingId) {
        self.outer.paddr_reads.borrow_mut().insert(m);
    }

    fn callee(&self, alias: &str, name: &str) -> Result<FfnId, String> {
        let Some(&module) = self.outer.aliases.get(alias) else {
            return Err(format!("import alias '{alias}' is not declared"));
        };
        let file = &self.outer.foreign.modules[module];
        let Some(index) = file.exports.iter().position(|f| f.name == name) else {
            return Err(format!("foreign function '{alias}.{name}' is not declared"));
        };
        let at = ForeignFnRef {
            module,
            index: u32::try_from(index).expect("fewer than 2^32 exports"),
        };
        let mut called = self.outer.called.borrow_mut();
        if let Some(id) = called
            .at
            .iter_enumerated()
            .find_map(|(id, &r)| (r == at).then_some(id))
        {
            return Ok(id);
        }
        let structs = |s: &str| self.outer.names.structs.get(s).copied();
        let (params, ret) = signature(&file.exports[index], file.lang(), &structs)
            .map_err(|why| format!("'{alias}.{name}' has a type fic cannot express: {why}"))?;
        called.sigs.push(ForeignFn {
            name: name.to_owned(),
            params,
            ret,
            variadic: file.exports[index].variadic,
        });
        Ok(called.at.push(at))
    }

    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.outer.names)
    }

    fn undeclared(&self, name: &str) -> String {
        match self.outer.process_vars.get(name) {
            Some(p) if self.event => format!(
                "variable '{name}' is not declared (process '{p}' declares '{name}'; \
                 an event sees only its carriers)"
            ),
            _ => format!("variable '{name}' is not declared"),
        }
    }

    fn file(&self) -> &str {
        self.outer.file
    }

    fn context(&self) -> &str {
        &self.context
    }
}

impl Outer<'_, '_> {
    /// What a body variable called `name` would shadow, if anything.
    pub(super) fn shadowed(&self, name: &str) -> Option<&'static str> {
        if self.locals.contains_key(name) {
            Some("local variable")
        } else if self.mappings.contains_key(name) {
            Some("mapping")
        } else if self.names.consts.contains_key(name) {
            Some("constant")
        } else {
            None
        }
    }
}
