//! The root of the resolved AST, the types every family shares, and
//! [`build`], which builds the tree from a checked AST.
//!
//! [`Rast`] holds the system's arenas, one [`Program`] per `.fi`, and the
//! imported files' paths. It owns its data: names, spans and file names
//! are copied, so it outlives the AST it was built from.
//!
//! `build` resolves every name, rejecting duplicates and checking the
//! system's rules (`check.rs`), and lays out the vaddrs (`layout.rs`). A
//! declaration's id is its position in the AST: any error fails the build,
//! so on success every declaration was built.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{
    ArraySize, Fiducia, MemoryRegionDecl, PrimitiveType, ProtectionDomainDecl, StructDecl,
    StructField, Type,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::ForeignModules;

use super::id::{
    ChanId, ConstId, IdVec, Idx, LocalId, LocalStructId, ModuleId, MrId, PdId, ProcId, ProgId,
    StructId,
};
use super::{check, ids, layout, program, system};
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
    /// Each PD's IRQ channel id, for a PD with an IRQ: what its
    /// `notified(ch)` receives for the interrupt. Deprecated, with
    /// `ids.rs`: Microkit's, not the language's.
    pub irq_ids: IdVec<PdId, Option<u32>>,
    /// One program per `.fi`, in file-discovery order.
    pub programs: IdVec<ProgId, Program>,
    /// Every imported file, by its normalised path: the key into
    /// [`ForeignModules`], which holds the
    /// files' contents.
    pub modules: IdVec<ModuleId, PathBuf>,
}

impl Rast {
    /// A type as it was written, its local structs `program`'s.
    ///
    /// # Panics
    ///
    /// If `t` names a local struct and `program` is `None`.
    #[must_use]
    pub fn written(&self, t: &TypeRef, program: Option<&Program>) -> Type {
        match t {
            TypeRef::Prim(p) => Type::Primitive(*p),
            TypeRef::Struct(StructRef::System(id)) => Type::Struct(self.structs[*id].name.clone()),
            TypeRef::Struct(StructRef::Local(id)) => {
                let program = program.expect("a local struct is written in a program");
                Type::Struct(program.structs[*id].name.clone())
            }
            TypeRef::Array { elem, len } => Type::Array {
                elem: Box::new(self.written(elem, program)),
                size: match len {
                    ArrayLen::Lit(n) => ArraySize::Lit(*n),
                    ArrayLen::Const(id) => ArraySize::Named(self.consts[*id].name.clone()),
                },
            },
        }
    }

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
        self.rast.written(t, Some(self.program))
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
    pub fn callee(&self, callee: &Callee) -> (&'a str, &'a str) {
        let alias = self.program.imports[callee.import].alias.as_str();
        let module = self
            .foreign
            .get(&self.rast.modules[callee.function.module])
            .expect("a read function's module is loaded");
        (alias, &module.ffi[callee.function.index as usize].name)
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
) -> Result<(Rast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let names = Names::new(fiducia, &mut errors);
    let vaddrs = layout::layout(fiducia, &names, &mut errors);
    let ids = ids::allocate(fiducia, &names, &mut errors);
    let mut rast = system::build(&fiducia.system, &names, &vaddrs, &ids, &mut errors);
    for pd_program in &fiducia.programs {
        if let Some(program) =
            program::build(pd_program, &mut rast, &names, foreign, &vaddrs, &mut errors)
        {
            rast.programs.push(program);
        }
    }
    for module in foreign.iter() {
        let functions = module.ffi.iter().map(|f| (f.name.as_str(), &f.span));
        let file = module.path.display().to_string();
        reject_duplicates("foreign function", functions, &file, &mut errors);
    }
    check::check(fiducia, &names, &mut errors);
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
    fn new(fiducia: &'s Fiducia, errors: &mut Vec<Diagnostic>) -> Self {
        let system = &fiducia.system;
        let file = system.filename.as_str();
        let mrs = system
            .memory_regions
            .iter()
            .map(|m| (m.name.as_str(), &m.span));
        reject_duplicates("memory region", mrs, file, errors);
        let pds = system
            .protection_domains
            .iter()
            .map(|p| (p.name.as_str(), &p.span));
        reject_duplicates("protection domain", pds, file, errors);
        let chans = system.channels.iter().map(|c| (c.name.as_str(), &c.span));
        reject_duplicates("channel", chans, file, errors);
        let structs = system.structs.iter().map(|s| (s.name.as_str(), &s.span));
        reject_duplicates("struct", structs, file, errors);
        let consts = system.consts.iter().map(|c| (c.name.as_str(), &c.span));
        reject_duplicates("constant", consts, file, errors);
        Self {
            mrs: index(system.memory_regions.iter().map(|m| m.name.as_str())),
            pds: index(system.protection_domains.iter().map(|p| p.name.as_str())),
            chans: index(system.channels.iter().map(|c| c.name.as_str())),
            structs: index(system.structs.iter().map(|s| s.name.as_str())),
            consts: index(system.consts.iter().map(|c| c.name.as_str())),
        }
    }
}

/// Report each declaration of a name already declared, of the same kind,
/// at its own span; the first declaration is the one every use resolves to.
pub(super) fn reject_duplicates<'s>(
    kind: &str,
    decls: impl Iterator<Item = (&'s str, &'s Range<usize>)>,
    file: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let mut seen = HashSet::new();
    for (name, span) in decls {
        if !seen.insert(name) {
            errors.push(Diagnostic::at(
                format!("{kind} '{name}' declared more than once"),
                span.clone(),
                file.to_owned(),
            ));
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

/// Test support: the resolved AST of inline sources, no import read.
#[cfg(test)]
pub(crate) fn built(
    fis: &str,
    programs: &[(&str, &str)],
) -> Result<(Rast, Diagnostics), Diagnostics> {
    built_with(fis, programs, &[])
}

/// Test support: as [`built`], with each of `modules` read as the imported
/// file `path` from `source`: a `.pnk` by the Pancake reader, which needs
/// no toolchain; a `.h` or `.c` through libclang.
#[cfg(test)]
pub(crate) fn built_with(
    fis: &str,
    programs: &[(&str, &str)],
    modules: &[(&str, &str)],
) -> Result<(Rast, Diagnostics), Diagnostics> {
    use std::path::Path;

    use crate::ast::PdProgram;
    use crate::foreign::{parse as parse_foreign, ForeignLang};
    use crate::parser::{parse_program, parse_system};

    let mut foreign = ForeignModules::new();
    for (path, source) in modules {
        let lang = if Path::new(path).extension().is_some_and(|x| x == "pnk") {
            ForeignLang::Pancake
        } else {
            ForeignLang::C
        };
        let module = parse_foreign(source, Path::new(path), PathBuf::from(path), lang, &[])
            .unwrap_or_else(|e| panic!("failed to read {path} (a .h needs libclang): {e}"));
        foreign.insert(module);
    }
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
    build(&fiducia, &foreign)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIS: &str = "
        struct Slot { tag: byte; }
        const N: uint32 = 4;
        MemoryRegion buf(0x1000);
        ProtectionDomain client(100);
        ProtectionDomain server(200);
        Chan link = client <-> server;
    ";

    #[test]
    fn duplicate_system_declarations_are_each_reported_at_the_later_one() {
        let fis = "MemoryRegion buf(0x1000);
                   MemoryRegion buf(0x2000);
                   ProtectionDomain a(100);
                   ProtectionDomain a(101);
                   ProtectionDomain b(102);
                   Chan link = a --> b;
                   Chan link = a --> b;";
        let err = built(fis, &[]).expect_err("three duplicates");
        let text = err.to_string();
        for expected in [
            "memory region 'buf' declared more than once",
            "protection domain 'a' declared more than once",
            "channel 'link' declared more than once",
        ] {
            assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
        }
        assert_eq!(text.matches("declared more than once").count(), 3, "{text}");
        // Each points at the second declaration, in the .fis.
        let seconds = [
            fis.rfind("MemoryRegion buf").unwrap(),
            fis.rfind("ProtectionDomain a").unwrap(),
            fis.rfind("Chan link").unwrap(),
        ];
        for d in err
            .0
            .iter()
            .filter(|d| d.message().contains("more than once"))
        {
            assert_eq!(d.filename(), Some("test.fis"));
            let start = d.span().start;
            assert!(
                seconds.iter().any(|&s| start <= s && s < start + 40),
                "span start {start} does not sit on a second declaration"
            );
        }
    }

    #[test]
    fn duplicate_program_declarations_are_reported_in_that_file() {
        let fi = r#"import "c/a.h" as dbg;
                    import "c/b.h" as dbg;
                    Mapping m(buf, "rw");
                    Mapping m(buf, "r");
                    struct L { a: byte; }
                    struct L { b: byte; }
                    counter: uint32;
                    counter: uint32;
                    evt tick: counter = 1;
                    evt tick: counter = 2;
                    proc Init() { Skip; }
                    proc Init() { Skip; }"#;
        let err = built(FIS, &[("client", fi)]).expect_err("duplicates");
        let duplicates: Vec<_> = err
            .0
            .iter()
            .filter(|d| d.message().contains("declared more than once"))
            .collect();
        let text: Vec<&str> = duplicates.iter().map(|d| d.message()).collect();
        for expected in [
            "import alias 'dbg' declared more than once",
            "mapping 'm' declared more than once",
            "struct 'L' declared more than once",
            "variable 'counter' declared more than once",
            "event 'tick' declared more than once",
            "process 'Init' declared more than once",
        ] {
            assert!(text.contains(&expected), "missing `{expected}` in {text:?}");
        }
        assert_eq!(duplicates.len(), 6, "{text:?}");
        assert!(duplicates.iter().all(|d| d.filename() == Some("client.fi")));
    }

    #[test]
    fn duplicate_system_structs_and_consts_are_reported() {
        let fis = "struct S { a: byte; }
                   struct S { b: byte; }
                   const N: uint32 = 1;
                   const N: uint32 = 2;";
        let text = built(fis, &[]).expect_err("duplicates").to_string();
        assert!(
            text.contains("struct 'S' declared more than once"),
            "{text}"
        );
        assert!(
            text.contains("constant 'N' declared more than once"),
            "{text}"
        );
    }

    #[test]
    fn a_local_struct_may_not_shadow_a_system_struct() {
        let err = built(
            "struct Packet { id: uint32; }\nProtectionDomain p(100);",
            &[("p", "struct Packet { id: uint64; }")],
        )
        .expect_err("shadowing");
        assert_eq!(err.0.len(), 1, "{err}");
        let d = &err.0[0];
        assert!(
            d.message()
                .contains("struct 'Packet' shadows the system struct of the same name"),
            "{}",
            d.message()
        );
        assert_eq!(d.filename(), Some("p.fi"));
    }

    #[test]
    fn the_same_name_across_kinds_is_legal() {
        let fis = "MemoryRegion a(0x1000);
                   ProtectionDomain a(100);
                   ProtectionDomain b(101);
                   Chan a = a --> b;";
        assert!(built(fis, &[]).is_ok());
    }
}
