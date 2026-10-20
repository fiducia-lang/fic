//! What one program's ids name: the accessors a backend reads `tast`
//! through, beside the Ccfg's graphs.

use crate::rast::{
    Callee, ChanId, IdVec, LocalId, Mapping, MappingId, PdId, ProcId, StructRef, VarRef,
};

use super::{Channel, Field, Local, Program, Struct, Tast, Ty};

/// One program, with the project its ids index.
#[derive(Debug, Clone, Copy)]
pub struct ProgramView<'a> {
    /// The project.
    pub tast: &'a Tast,
    /// The program's protection domain, its id in the project.
    pub pd: PdId,
    /// The program.
    pub program: &'a Program,
}

impl<'a> ProgramView<'a> {
    /// `pd`'s program in `tast`.
    #[must_use]
    pub fn new(tast: &'a Tast, pd: PdId) -> Self {
        Self {
            tast,
            pd,
            program: &tast.programs[pd],
        }
    }

    /// The name `var` denotes in the body of `process`.
    #[must_use]
    pub fn var(&self, process: ProcId, var: VarRef) -> &'a str {
        self.var_in(&self.program.processes[process].locals, var)
    }

    /// The name `var` denotes in a body whose locals are `locals`.
    #[must_use]
    pub fn var_in(&self, locals: &'a IdVec<LocalId, Local>, var: VarRef) -> &'a str {
        match var {
            VarRef::Local(id) => &locals[id].name,
            VarRef::Global(id) => &self.program.globals[id].name,
            VarRef::Const(id) => &self.tast.consts[id].name,
        }
    }

    /// A channel.
    #[must_use]
    pub fn chan(&self, chan: ChanId) -> &'a Channel {
        &self.tast.chans[chan]
    }

    /// A call's import alias and function name.
    #[must_use]
    pub fn callee(&self, callee: &Callee) -> (&'a str, &'a str) {
        let import = &self.program.imports[callee.import];
        let function = &import.phi[callee.function.index as usize];
        (&import.alias, &function.name)
    }

    /// Every mapping in this program's protection domain, with its id, in
    /// declaration order: the buffer at each of its channel ends, in
    /// channel order, then its own.
    pub fn mappings(&self) -> impl Iterator<Item = (MappingId, &'a Mapping)> {
        let pd = self.pd;
        self.tast
            .mappings
            .iter_enumerated()
            .filter(move |(_, m)| m.pd == pd)
    }

    /// A struct, system or this program's.
    #[must_use]
    pub fn struct_of(&self, s: StructRef) -> &'a Struct {
        match s {
            StructRef::System(id) => &self.tast.structs[id],
            StructRef::Local(id) => &self.program.structs[id],
        }
    }

    /// Field `index` of a value of struct type `base`.
    ///
    /// # Panics
    ///
    /// If `base` is not a struct type: `tast` types `e.f` only on one.
    #[must_use]
    pub fn field(&self, base: &Ty, index: u32) -> &'a Field {
        let Ty::Struct(s) = base else {
            panic!("a field of a non-struct {base:?}");
        };
        &self.struct_of(*s).fields[index as usize]
    }
}
