//! The root of the resolved AST, the types every family shares, and
//! [`build`], which builds the tree from a checked AST.
//!
//! [`Rast`] holds the system's arenas, one [`Program`] per `.fi`, and the
//! imported files' paths. It owns its data: names, spans and file names
//! are copied, so it outlives the AST it was built from.
//!
//! `build` runs after the front end's passes, so every name it looks up
//! has been checked. It keeps its own name → id maps rather than reading
//! the symbol table: each declaration's id is its position in the AST,
//! duplicates having been rejected. A lookup that fails all the same is
//! reported as an ordinary diagnostic.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{ArraySize, Fiducia, Phase, PrimitiveType, Type};
use crate::error::Diagnostics;
use crate::foreign::ForeignModules;
use crate::pass::layout::VaddrLayout;

use super::id::{
    ChanId, ConstId, EventId, IdVec, Idx, LocalId, LocalStructId, MappingId, ModuleId, MrId, PdId,
    ProcId, ProgId, StructId,
};
use super::{program, system};
use super::{Callee, Channel, Composition, Const, MemoryRegion, Pd, Program, Struct, VarRef};

/// A resolved project: every name a reference to the node it denotes.
#[derive(Debug, Clone, Serialize)]
pub struct Rast {
    /// The `.fis` file, for diagnostics.
    pub file: String,
    /// Memory regions, in source order.
    pub mrs: IdVec<MrId, MemoryRegion>,
    /// Protection domains, in source order.
    pub pds: IdVec<PdId, Pd>,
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
    /// [`ForeignModules`](crate::foreign::ForeignModules), which stays the store of the files' contents
    /// beside the tree (as rustc's crate store beside HIR).
    pub modules: IdVec<ModuleId, PathBuf>,
}

/// The resolved phase of the tree: every name an id.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Resolved;

impl Phase for Resolved {
    type Var = VarRef;
    type Callee = Callee;
    type Type = TypeRef;
    /// By name until `tast`, which knows the base's type.
    type Field = String;
    type Vaddr = MappingId;
    type Proc = ProcId;
    type Event = EventId;
    type Chan = ChanId;
    type Binder = LocalId;
    type Decl = LocalId;
}

/// A type as written, its names resolved. Lowering it to a semantic type
/// is `tast`'s.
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
            let pd = program.pd;
            let id = rast.programs.push(program);
            rast.pds[pd].program = Some(id);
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
pub(super) fn built(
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
