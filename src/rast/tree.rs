//! The root of the resolved AST, the types every family shares, and
//! [`build`], which builds the tree from a checked AST.
//!
//! [`Rast`] holds the system's arenas, one [`Program`] per `.fi`, and the
//! imported files' paths. It owns its data: names, spans and file names
//! are copied, so it outlives the AST it was built from.
//!
//! `build` runs after the front end's passes, so every name it looks up
//! has been checked and each declaration's id is its position in the AST,
//! duplicates having been rejected. A lookup that fails all the same is
//! reported as an ordinary diagnostic.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{
    ArraySize, Fiducia, MemoryRegionDecl, PrimitiveType, ProtectionDomainDecl, StructDecl,
    StructField, Type,
};
use crate::error::Diagnostics;
use crate::foreign::ForeignModules;
use crate::pass::layout::VaddrLayout;

use super::id::{
    ChanId, ConstId, IdVec, Idx, ImportId, LocalId, LocalStructId, ModuleId, MrId, PdId, ProcId,
    ProgId, StructId,
};
use super::{program, system};
use super::{Callee, Channel, Composition, Const, Local, Program, Struct, VarRef};

/// A resolved project: every name a reference to the node it denotes.
#[derive(Debug, Clone, Serialize)]
pub struct Rast {
    /// The `.fis` file, for diagnostics.
    pub file: String,
    /// Memory regions, in source order.
    pub mrs: IdVec<MrId, MemoryRegionDecl>,
    /// Protection domains, in source order.
    pub pds: IdVec<PdId, ProtectionDomainDecl>,
    /// Channels, in source order.
    pub chans: IdVec<ChanId, Channel>,
    /// System structs, in source order.
    pub structs: IdVec<StructId, Struct>,
    /// System consts, in source order.
    pub consts: IdVec<ConstId, Const>,
    /// The `System =` composition, if written.
    pub composition: Option<Composition>,
    /// One program per `.fi`, in file-discovery order.
    pub programs: IdVec<ProgId, Program>,
    /// Every imported file, by its normalised path: the key into
    /// [`ForeignModules`], which holds the
    /// files' contents.
    pub modules: IdVec<ModuleId, PathBuf>,
}

impl Rast {
    /// The program implementing `pd`, if it has one.
    #[must_use]
    pub fn program(&self, pd: PdId) -> Option<&Program> {
        self.programs.iter().find(|p| p.pd == pd)
    }
}

/// What the ids in one program's bodies name.
#[derive(Debug, Clone, Copy)]
pub struct ProgramView<'a> {
    /// The project.
    pub rast: &'a Rast,
    /// The program.
    pub program: &'a Program,
    /// The modules `rast` was built against.
    pub foreign: &'a ForeignModules,
}

impl<'a> ProgramView<'a> {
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
            VarRef::Const(id) => &self.rast.consts[id].name,
        }
    }

    /// A struct as it was written.
    #[must_use]
    pub fn written_struct(&self, s: &Struct) -> StructDecl {
        StructDecl {
            name: s.name.clone(),
            fields: s
                .fields
                .iter()
                .map(|f| StructField {
                    name: f.name.clone(),
                    ty: self.written(&f.ty),
                    span: f.span.clone(),
                })
                .collect(),
            span: s.span.clone(),
        }
    }

    /// A type as it was written.
    #[must_use]
    pub fn written(&self, t: &TypeRef) -> Type {
        match t {
            TypeRef::Prim(p) => Type::Primitive(*p),
            TypeRef::Struct(StructRef::System(id)) => {
                Type::Struct(self.rast.structs[*id].name.clone())
            }
            TypeRef::Struct(StructRef::Local(id)) => {
                Type::Struct(self.program.structs[*id].name.clone())
            }
            TypeRef::Array { elem, len } => Type::Array {
                elem: Box::new(self.written(elem)),
                size: match len {
                    ArrayLen::Lit(n) => ArraySize::Lit(*n),
                    ArrayLen::Const(id) => ArraySize::Named(self.rast.consts[*id].name.clone()),
                },
            },
        }
    }

    /// A channel's name.
    #[must_use]
    pub fn chan(&self, chan: ChanId) -> &'a str {
        &self.rast.chans[chan].name
    }

    /// A call's import alias and function name.
    ///
    /// # Panics
    ///
    /// If `foreign` is not the store `rast` was built against.
    #[must_use]
    pub fn callee(&self, callee: &'a Callee) -> (&'a str, &'a str) {
        let alias = |import: ImportId| self.program.imports[import].alias.as_str();
        match callee {
            Callee::Foreign { import, function } => {
                let module = self
                    .foreign
                    .get(&self.rast.modules[function.module])
                    .expect("a read function's module is loaded");
                (alias(*import), &module.ffi[function.index as usize].name)
            }
            Callee::Unread { import, name } => (alias(*import), name),
        }
    }
}

/// A type as written, its names resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum TypeRef {
    /// `int32`, `bool`, `Address`, ...
    Prim(PrimitiveType),
    /// A struct.
    Struct(StructRef),
    /// `T[N]`.
    Array {
        /// Element type.
        elem: Box<TypeRef>,
        /// Element count.
        len: ArrayLen,
    },
}

/// A struct a type names: the system's, or the enclosing program's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StructRef {
    /// In [`Rast::structs`].
    System(StructId),
    /// In the enclosing [`Program::structs`].
    Local(LocalStructId),
}

/// An array's element count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ArrayLen {
    /// A literal count.
    Lit(u64),
    /// A system const.
    Const(ConstId),
}

/// Build the resolved AST of a project the front end has checked.
///
/// Returns the tree and its warnings (a body variable shadowing a global,
/// a mapping or a const).
///
/// # Errors
///
/// A `.fi` that names no protection domain, any name that does not
/// resolve, a body variable redeclared in scope, an assignment to a
/// carrier or a const, an entry point with parameters.
pub fn build<'s>(
    fiducia: &'s Fiducia,
    foreign: &ForeignModules,
    layout: &VaddrLayout<'s>,
) -> Result<(Rast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let names = Names::new(fiducia);
    let mut rast = system::build(&fiducia.system, &names, layout, &mut errors);
    for pd_program in &fiducia.programs {
        if let Some(program) =
            program::build(pd_program, &mut rast, &names, foreign, layout, &mut errors)
        {
            rast.programs.push(program);
        }
    }
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (rast, warnings))
}

/// The system's names, each to its id: a declaration's position in the
/// AST, the first of a name winning.
pub(super) struct Names<'s> {
    pub mrs: HashMap<&'s str, MrId>,
    pub pds: HashMap<&'s str, PdId>,
    pub chans: HashMap<&'s str, ChanId>,
    pub structs: HashMap<&'s str, StructId>,
    pub consts: HashMap<&'s str, ConstId>,
}

impl<'s> Names<'s> {
    fn new(fiducia: &'s Fiducia) -> Self {
        let system = &fiducia.system;
        Self {
            mrs: index(system.memory_regions.iter().map(|m| m.name.as_str())),
            pds: index(system.protection_domains.iter().map(|p| p.name.as_str())),
            chans: index(system.channels.iter().map(|c| c.name.as_str())),
            structs: index(system.structs.iter().map(|s| s.name.as_str())),
            consts: index(system.consts.iter().map(|c| c.name.as_str())),
        }
    }
}

/// Each name to the position of its first occurrence.
pub(super) fn index<'s, I: Idx>(names: impl Iterator<Item = &'s str>) -> HashMap<&'s str, I> {
    let mut map = HashMap::new();
    for (i, name) in names.enumerate() {
        map.entry(name).or_insert_with(|| I::new(i));
    }
    map
}

/// Resolve the names in a type: structs program-local first (`local`),
/// then the system's; array lengths against the system consts.
pub(super) fn type_ref(
    ty: &Type,
    names: &Names<'_>,
    local: Option<&HashMap<&str, LocalStructId>>,
) -> Result<TypeRef, String> {
    Ok(match ty {
        Type::Primitive(p) => TypeRef::Prim(*p),
        Type::Struct(name) => {
            let local = local.and_then(|l| l.get(name.as_str())).copied();
            TypeRef::Struct(match (local, names.structs.get(name.as_str())) {
                (Some(id), _) => StructRef::Local(id),
                (None, Some(&id)) => StructRef::System(id),
                (None, None) => return Err(format!("struct '{name}' is not declared")),
            })
        }
        Type::Array { elem, size } => TypeRef::Array {
            elem: Box::new(type_ref(elem, names, local)?),
            len: match size {
                ArraySize::Lit(n) => ArrayLen::Lit(*n),
                ArraySize::Named(c) => match names.consts.get(c.as_str()) {
                    Some(&id) => ArrayLen::Const(id),
                    None => return Err(format!("constant '{c}' is not declared")),
                },
            },
        },
    })
}

/// Test support: the resolved AST of inline sources, after the passes
/// `front_end` runs before it.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Rast, Diagnostics), Diagnostics> {
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::{layout::layout, resolve::resolve, symtab::build as build_symtab};

    let mut system = parse_system(fis).expect("fis parses");
    system.filename = "test.fis".to_owned();
    let programs = programs
        .iter()
        .map(|(pd, src)| {
            let mut program = parse_program(src).expect("fi parses");
            program.filename = format!("{pd}.fi");
            program.resolve_imports_as_written();
            PdProgram {
                pd_name: (*pd).to_owned(),
                program,
            }
        })
        .collect();
    let fiducia = Fiducia { system, programs };
    let table = build_symtab(&fiducia, ForeignModules::none()).expect("declares");
    resolve(&table).expect("resolves");
    let layout = layout(&table).expect("lays out");
    build(&fiducia, ForeignModules::none(), &layout)
}
