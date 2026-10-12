//! What a name in a body denotes: the body's frames, innermost first,
//! then the program's globals, then the system's consts (`BodyScope`);
//! and the program's and system's declarations a body can name
//! (`Outer`). The scope rules themselves are `body.rs`'s walk.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::ast::Type;
use crate::foreign::ForeignModules;

use super::expr::Scope;
use super::id::{
    EventId, GlobalId, IdVec, ImportId, LocalId, LocalStructId, MappingId, ModuleId, ProcId,
};
use super::tree::{type_ref, Names};
use super::{Callee, ForeignFnRef, Import, TypeRef, VarRef};

/// What a body's names can denote beyond its own frames: the program's
/// declarations and the system's.
pub(super) struct Outer<'a, 's> {
    pub names: &'a Names<'s>,
    pub local_structs: &'a HashMap<&'s str, LocalStructId>,
    pub file: &'a str,
    pub globals: HashMap<&'s str, GlobalId>,
    pub mappings: HashMap<&'s str, MappingId>,
    pub events: HashMap<&'s str, EventId>,
    pub processes: HashMap<&'s str, ProcId>,
    /// Each process's parameter count, and each event's carrier count.
    pub arity: (IdVec<ProcId, usize>, IdVec<EventId, usize>),
    pub imports: &'a IdVec<ImportId, Import>,
    pub modules: &'a IdVec<ModuleId, PathBuf>,
    pub foreign: &'a ForeignModules,
    /// Each process variable's name, to the process declaring it: the hint
    /// when an event names one.
    pub process_vars: HashMap<String, String>,
}

/// A body's names at one point of the walk: the frames in scope, inside
/// the program and the system.
pub(super) struct BodyScope<'w, 'a, 's> {
    pub outer: &'w Outer<'a, 's>,
    /// `process 'P': ` or `event 'e': `.
    pub context: String,
    pub event: bool,
    /// Each variable in scope, innermost last.
    pub frames: Vec<(String, LocalId)>,
}

impl Scope for BodyScope<'_, '_, '_> {
    fn var(&self, name: &str) -> Option<VarRef> {
        if let Some((_, id)) = self.frames.iter().rev().find(|(n, _)| n == name) {
            return Some(VarRef::Local(*id));
        }
        if let Some(&g) = self.outer.globals.get(name) {
            return Some(VarRef::Global(g));
        }
        self.outer.names.consts.get(name).map(|&c| VarRef::Const(c))
    }

    fn mapping(&self, name: &str) -> Option<MappingId> {
        self.outer.mappings.get(name).copied()
    }

    fn callee(&self, alias: &str, name: &str) -> Result<Callee, String> {
        let Some((id, import)) = self
            .outer
            .imports
            .iter_enumerated()
            .find(|(_, i)| i.alias == alias)
        else {
            return Err(format!("import alias '{alias}' is not declared"));
        };
        let module = self.outer.foreign.get(&self.outer.modules[import.module]);
        match module {
            Some(m) if m.complete => match m.ffi.iter().position(|f| f.name == name) {
                Some(index) => Ok(Callee::Foreign {
                    import: id,
                    function: ForeignFnRef {
                        module: import.module,
                        index: u32::try_from(index).expect("fewer than 2^32 functions"),
                    },
                }),
                None => Err(format!("foreign function '{alias}.{name}' is not declared")),
            },
            _ => Ok(Callee::Unread {
                import: id,
                name: name.to_owned(),
            }),
        }
    }

    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String> {
        type_ref(ty, self.outer.names, Some(self.outer.local_structs))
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
        if self.globals.contains_key(name) {
            Some("program variable")
        } else if self.mappings.contains_key(name) {
            Some("mapping")
        } else if self.names.consts.contains_key(name) {
            Some("constant")
        } else {
            None
        }
    }
}
