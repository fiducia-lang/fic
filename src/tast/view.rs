//! What one program's ids name: the accessors a backend reads the `tcx`
//! and `tast` through, beside the Ccfg's graphs.

use crate::rast::{
    self, Callee, ChanId, IdVec, LocalId, Mapping, ProcId, ProgId, StructRef, VarRef,
};

use super::{Field, Local, Program, StructView, Tcx, Ty};

/// One program, with the context its ids index.
#[derive(Debug, Clone, Copy)]
pub struct ProgramView<'a> {
    /// The context.
    pub tcx: &'a Tcx,
    /// The program's id.
    pub id: ProgId,
    /// The program, typed.
    pub program: &'a Program,
}

impl<'a> ProgramView<'a> {
    /// The program's declarations.
    #[must_use]
    pub fn decls(&self) -> &'a rast::Program {
        &self.tcx.decls.programs[self.id]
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
            VarRef::Const(id) => &self.tcx.decls.consts[id].name,
        }
    }

    /// A channel.
    #[must_use]
    pub fn chan(&self, chan: ChanId) -> &'a rast::Channel {
        &self.tcx.decls.chans[chan]
    }

    /// A channel's payload type, `Σ(c)`.
    #[must_use]
    pub fn payload(&self, chan: ChanId) -> &'a Ty {
        &self.tcx.payloads[chan]
    }

    /// A call's import alias and function name.
    #[must_use]
    pub fn callee(&self, callee: &Callee) -> (&'a str, &'a str) {
        let import = &self.program.imports[callee.import];
        let function = &import.phi[callee.function.index as usize];
        (&import.alias, &function.name)
    }

    /// Every mapping in this program's protection domain: its own, then
    /// the buffer at each of its channel ends, in channel order.
    pub fn mappings(&self) -> impl Iterator<Item = &'a Mapping> {
        let chans = &self.tcx.decls.chans;
        let buffers = self
            .program
            .chans
            .iter_enumerated()
            .filter_map(move |(chan, end)| {
                let buffer = chans[chan].buffer.as_ref()?;
                Some(buffer.mapping(end.as_ref()?.endpoint))
            });
        self.program.mappings.iter().chain(buffers)
    }

    /// A struct, system or this program's.
    #[must_use]
    pub fn struct_of(&self, s: StructRef) -> StructView<'a> {
        match s {
            StructRef::System(id) => self.tcx.structure(id),
            StructRef::Local(id) => StructView {
                decl: &self.decls().structs[id],
                layout: &self.program.structs[id],
            },
        }
    }

    /// Field `index` of a value of struct type `base`.
    ///
    /// # Panics
    ///
    /// If `base` is not a struct type: `tast` types `e.f` only on one.
    #[must_use]
    pub fn field(&self, base: &Ty, index: u32) -> Field<'a> {
        let Ty::Struct(s) = base else {
            panic!("a field of a non-struct {base:?}");
        };
        self.struct_of(*s).field(index as usize)
    }
}
