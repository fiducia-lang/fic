//! The root of the resolved AST, the types every family shares, and
//! [`build`], which builds the tree from a checked AST.
//!
//! [`Env`] holds the system's arenas, one [`Program`] per protection
//! domain, and the imported files. It owns its data: names, spans and
//! file names are copied, so it outlives the AST it was built from, and
//! the loaded files are moved in.
//!
//! `build` resolves every name, rejecting duplicates and checking the
//! system's rules (`check.rs`), and lays out the vaddrs (`layout.rs`). A
//! declaration's id is its position in the AST: any error fails the build,
//! so on success every declaration was built. A program's id is its
//! protection domain's: `build` walks the PDs and takes each one's `.fi`
//! by name, so a PD without a program, a file naming no PD, and a second
//! file for one PD are each an error.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde::Serialize;

use crate::ast::{
    ArraySize, Fiducia, MemoryRegionDecl, PdProgram, PrimitiveType, ProtectionDomainDecl, Type,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::{ForeignModule, ForeignModules};

use super::id::{
    ChanId, ConstId, IdVec, Idx, LocalStructId, MappingId, ModuleId, MrId, PdId, StructId,
};
use super::{check, ids, layout, program, system};
use super::{Channel, Composition, Const, Mapping, Program, Rast, Struct};

/// The environment: every declaration of a resolved project, each name a
/// reference to the node it denotes.
#[derive(Debug, Clone, Serialize)]
pub struct Env {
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
    /// One program per protection domain, by its id.
    pub programs: IdVec<PdId, Program>,
    /// Every mapping, each in its protection domain, in declaration order:
    /// each channel buffer at its two ends, in channel order, then the
    /// programs' own, in PD order.
    pub mappings: IdVec<MappingId, Mapping>,
    /// Every imported file, read, in the order the programs import them.
    pub modules: IdVec<ModuleId, ForeignModule>,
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
    /// In [`Env::structs`].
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

/// Build the resolved AST of a project the front end has checked, taking
/// in the files its imports loaded.
///
/// Returns the declarations, the bodies, and the warnings (a body variable
/// shadowing a global, a mapping or a const).
///
/// A project with no program at all is the `.fis` alone: what the data
/// layer is typed from (`foreign::export`), before any import is read.
///
/// # Errors
///
/// - a protection domain without a `.fi`, once there are programs;
/// - a `.fi` that names no protection domain, or a second one for the
///   same protection domain;
/// - an import whose file was not read;
/// - a name that does not resolve;
/// - a body variable redeclared in scope;
/// - an assignment to a carrier or a const;
/// - an entry point with parameters.
pub fn build<'s>(
    fiducia: &'s Fiducia,
    mut foreign: ForeignModules,
) -> Result<(Env, Rast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let names = Names::new(fiducia, &mut errors);
    let ids = ids::allocate(fiducia, &names, &mut errors);
    let mut env = system::build(&fiducia.system, &names, &ids, &mut errors);
    let mut rast = Rast::default();
    let files = files(fiducia, &names, &mut errors);
    for (index, decl) in fiducia.system.protection_domains.iter().enumerate() {
        let pd = PdId::new(index);
        if names.pds.get(decl.name.as_str()) != Some(&pd) {
            // A duplicate declaration, which `Names::new` reported: the
            // name's first declaration has the program.
            continue;
        }
        let Some(pd_program) = files.get(decl.name.as_str()) else {
            if fiducia.programs.is_empty() {
                // The `.fis` alone: what the data layer is typed from,
                // before any import is read.
                continue;
            }
            errors.push(Diagnostic::at(
                format!(
                    "protection domain '{}' has no program: no {}.fi",
                    decl.name, decl.name
                ),
                decl.span.clone(),
                fiducia.system.filename.clone(),
            ));
            continue;
        };
        let (program, body) =
            program::build(pd, pd_program, &mut env, &names, &mut foreign, &mut errors);
        env.programs.push(program);
        rast.programs.push(body);
    }
    layout::allocate(&mut env, &mut errors);
    for module in env.modules.iter() {
        let functions = module.ffi.iter().map(|f| (f.name.as_str(), &f.span));
        let file = module.path.display().to_string();
        reject_duplicates("foreign function", functions, &file, &mut errors);
    }
    check::check(fiducia, &names, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (env, rast, warnings))
}

/// Each protection domain's `.fi`, by the PD's name. A file naming no PD
/// and a second file for one PD are reported and left out: a file
/// implements one PD, and a PD is implemented by one file.
fn files<'s>(
    fiducia: &'s Fiducia,
    names: &Names<'_>,
    errors: &mut Vec<Diagnostic>,
) -> HashMap<&'s str, &'s PdProgram> {
    let mut files: HashMap<&str, &PdProgram> = HashMap::new();
    for pd_program in &fiducia.programs {
        let name = pd_program.pd_name.as_str();
        let file = pd_program.program.filename.clone();
        if !names.pds.contains_key(name) {
            errors.push(Diagnostic::at(
                format!(
                    "the system declares no protection domain '{name}' for this file to implement"
                ),
                0..0,
                file,
            ));
        } else if files.contains_key(name) {
            errors.push(Diagnostic::at(
                format!("protection domain '{name}' is implemented by more than one program"),
                0..0,
                file,
            ));
        } else {
            files.insert(name, pd_program);
        }
    }
    files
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
        for c in &system.consts {
            if c.name.chars().any(|ch| ch.is_ascii_lowercase()) {
                errors.push(Diagnostic::warn_at(
                    format!(
                        "constant '{}' should have an upper-case name: '{}'",
                        c.name,
                        c.name.to_ascii_uppercase()
                    ),
                    c.span.clone(),
                    file.to_owned(),
                ));
            }
        }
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
) -> Result<(Env, Rast, Diagnostics), Diagnostics> {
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
) -> Result<(Env, Rast, Diagnostics), Diagnostics> {
    use std::path::Path;

    use crate::foreign::{parse as parse_foreign, ForeignLang};

    let mut foreign = ForeignModules::new();
    for (path, source) in modules {
        let lang = if Path::new(path).extension().is_some_and(|x| x == "pnk") {
            ForeignLang::Pancake
        } else {
            ForeignLang::C
        };
        let module = parse_foreign(source, Path::new(path), Path::new(path).into(), lang, &[])
            .unwrap_or_else(|e| panic!("failed to read {path} (a .h needs libclang): {e}"));
        foreign.insert(module);
    }
    build(&ast_of(fis, programs), foreign)
}

/// Test support: the project of inline sources, its files named
/// `test.fis` and `<pd>.fi`, imports resolved as written. With no source
/// at all the project is the `.fis` alone; with some, a PD given none has
/// an empty `.fi`, as a fixture directory would, and a source naming no
/// PD is a program too, for `build` to reject.
#[cfg(test)]
pub(crate) fn ast_of(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};

    let mut system = parse_system(fis).expect("fis parses");
    system.filename = "test.fis".to_owned();
    let given = programs;
    let programs = system
        .protection_domains
        .iter()
        .filter(|_| !given.is_empty())
        .map(|pd| {
            let src = given
                .iter()
                .find(|(name, _)| *name == pd.name)
                .map_or("", |(_, src)| src);
            let mut program = parse_program(src).expect("fi parses");
            program.filename = format!("{}.fi", pd.name);
            program.resolve_imports_as_written();
            PdProgram {
                pd_name: pd.name.clone(),
                program,
            }
        })
        .chain(
            given
                .iter()
                .filter(|(name, _)| system.protection_domains.iter().all(|pd| pd.name != *name))
                .map(|(name, src)| {
                    let mut program = parse_program(src).expect("fi parses");
                    program.filename = format!("{name}.fi");
                    PdProgram {
                        pd_name: (*name).to_owned(),
                        program,
                    }
                }),
        )
        .collect();
    Fiducia { system, programs }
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
    fn a_constant_without_an_upper_case_name_is_warned_about() {
        let (_, _, warnings) = built(
            "const rounds: int = 5;\nconst Limit: int = 1;\nconst SLOT_2: int = 2;\n\
             ProtectionDomain a(1);",
            &[],
        )
        .expect("a warning, not an error");
        let messages: Vec<&str> = warnings.0.iter().map(Diagnostic::message).collect();
        assert_eq!(
            messages,
            [
                "constant 'rounds' should have an upper-case name: 'ROUNDS'",
                "constant 'Limit' should have an upper-case name: 'LIMIT'",
            ]
        );
        assert_eq!(warnings.0[0].filename(), Some("test.fis"));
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
    fn programs_are_indexed_by_their_pd() {
        // `b`'s file given first: each program lands at its PD's id.
        let (env, rast, _) = built(
            "ProtectionDomain a(1);\nProtectionDomain b(2);",
            &[("b", "x: int;"), ("a", "")],
        )
        .expect("builds");
        assert_eq!((env.programs.len(), rast.programs.len()), (2, 2));
        assert!(env.programs[PdId::new(0)].globals.is_empty());
        assert_eq!(env.programs[PdId::new(1)].globals.len(), 1);
        assert_eq!(env.programs[PdId::new(1)].file, "b.fi");
    }

    #[test]
    fn a_pd_without_a_program_is_reported_at_its_declaration() {
        let fis = "ProtectionDomain a(1);\nProtectionDomain b(2);";
        let mut fiducia = ast_of(fis, &[("a", "")]);
        fiducia.programs.retain(|p| p.pd_name != "b");
        let err = build(&fiducia, ForeignModules::new()).expect_err("b has no program");
        assert_eq!(err.0.len(), 1, "{err}");
        let d = &err.0[0];
        assert_eq!(d.message(), "protection domain 'b' has no program: no b.fi");
        assert_eq!(d.filename(), Some("test.fis"));
        assert_eq!(d.span().start, fis.find("ProtectionDomain b").unwrap());
    }

    #[test]
    fn a_second_program_for_one_pd_is_reported_in_that_file() {
        let mut fiducia = ast_of("ProtectionDomain a(1);", &[("a", "")]);
        let mut again = fiducia.programs[0].clone();
        again.program.filename = "a-again.fi".to_owned();
        fiducia.programs.push(again);
        let err = build(&fiducia, ForeignModules::new()).expect_err("two programs for a");
        assert_eq!(err.0.len(), 1, "{err}");
        let d = &err.0[0];
        assert_eq!(
            d.message(),
            "protection domain 'a' is implemented by more than one program"
        );
        assert_eq!(d.filename(), Some("a-again.fi"));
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
