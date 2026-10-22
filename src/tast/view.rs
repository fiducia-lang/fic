//! What one program's ids name: the accessors a backend reads the typed
//! environment and the typed bodies through, beside the Ccfg's graphs.

use crate::rast::{
    BodyVarId, Callee, ChanId, ChannelEnd, Endpoint, IdVec, Mapping, MappingId, PdId, ProcId,
    StructRef, VarRef,
};

use super::{BodyVar, Channel, Field, Program, ProgramBodies, Struct, Tast, Ty, TyEnv};

/// One program: its declarations in the typed environment, and its bodies.
#[derive(Debug, Clone, Copy)]
pub struct ProgramView<'a> {
    /// The typed environment.
    pub tenv: &'a TyEnv,
    /// The program's protection domain, its id in the project.
    pub pd: PdId,
    program: &'a ProgramBodies,
}

impl<'a> ProgramView<'a> {
    /// Program `id`: its declarations in `tenv`, its bodies in `tast`.
    #[must_use]
    pub fn new(tast: &'a Tast, pd: PdId) -> Self {
        Self {
            tenv: &tast.tenv,
            pd,
            program: &tast.bodies[pd],
        }
    }

    /// The program's bodies.
    #[must_use]
    pub fn program(&self) -> &'a ProgramBodies {
        self.program
    }

    /// The program's declarations, typed.
    #[must_use]
    pub fn decls(&self) -> &'a Program {
        &self.tenv.programs[self.pd]
    }

    /// The name `var` denotes in the body of `process`.
    #[must_use]
    pub fn var(&self, process: ProcId, var: VarRef) -> &'a str {
        self.var_in(&self.program.processes[process].body_vars, var)
    }

    /// The name `var` denotes in a body whose variables are `body_vars`.
    #[must_use]
    pub fn var_in(&self, body_vars: &'a IdVec<BodyVarId, BodyVar>, var: VarRef) -> &'a str {
        match var {
            VarRef::Body(id) => &body_vars[id].name,
            VarRef::Local(id) => &self.decls().locals[id].name,
            VarRef::Const(id) => &self.tenv.consts[id].name,
        }
    }

    /// A channel.
    #[must_use]
    pub fn chan(&self, chan: ChanId) -> &'a Channel {
        &self.tenv.chans[chan]
    }

    /// The program's end of each channel it is an endpoint of, in channel
    /// order.
    pub fn ends(&self) -> impl Iterator<Item = (ChanId, Endpoint, ChannelEnd)> + 'a {
        let pd = self.pd;
        self.tenv
            .chans
            .iter_enumerated()
            .filter_map(move |(id, ch)| ch.end(pd).map(|(endpoint, end)| (id, endpoint, end)))
    }

    /// Its IRQ's Microkit channel id, if it has an IRQ.
    #[must_use]
    pub fn irq_id(&self) -> Option<u32> {
        self.tenv.irq_ids[self.pd]
    }

    /// A call's import alias and function name.
    #[must_use]
    pub fn callee(&self, callee: &Callee) -> (&'a str, &'a str) {
        let alias = &self.decls().imports[callee.import].alias;
        let function =
            &self.tenv.modules[callee.function.module].ffi[callee.function.index as usize];
        (alias, &function.name)
    }

    /// Every mapping in this program's protection domain, with its id, in
    /// declaration order: the buffer at each of its channel ends, in
    /// channel order, then its own.
    pub fn mappings(&self) -> impl Iterator<Item = (MappingId, &'a Mapping)> {
        let pd = self.pd;
        self.tenv
            .mappings
            .iter_enumerated()
            .filter(move |(_, m)| m.pd == pd)
    }

    /// A struct, system or this program's.
    #[must_use]
    pub fn struct_of(&self, s: StructRef) -> &'a Struct {
        match s {
            StructRef::System(id) => &self.tenv.structs[id],
            StructRef::Local(id) => &self.decls().structs[id],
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
