//! The environment, resolved: [`Env`], the declarations it holds that
//! typing changes again ([`Const`], [`Struct`], [`Channel`], [`Program`]
//! with its [`Import`]s and [`Global`]s), and [`build`], which builds it
//! from a checked AST. What typing leaves as resolved is `base`'s.
//!
//! [`Env`] holds the system's arenas, one [`Program`] per protection
//! domain, every mapping, and the imported files. It owns its data: names,
//! spans and file names are copied, so it outlives the AST it was built
//! from, and the loaded files are moved in.
//!
//! `build` resolves every name (`system.rs` the `.fis`, `program.rs` each
//! `.fi`), rejecting duplicates and checking the system's rules
//! (`check.rs`), and lays out the vaddrs (`vaddr.rs`). A declaration's id
//! is its position in the AST: any error fails the build, so on success
//! every declaration was built. A program's id is its protection domain's.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast::{ArraySize, ChannelKind, Fiducia, MemoryRegionDecl, ProtectionDomainDecl, Type};
use crate::base::{
    ArrayLen, Buffer, ChanId, ChannelEnd, Composition, ConstId, Entry, EventDecl, EventId,
    GlobalId, IdVec, Idx, ImportId, LocalStructId, Mapping, MappingId, ModuleId, MrId, PdId,
    ProcId, ProcessDecl, StructId, StructRef, TypeRef,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::{ForeignLang, ForeignModule, ForeignModules};

use super::{check, mkids, program, system, vaddr};
use super::{Expr, Rast};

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
    /// `mkids.rs`: Microkit's, not the language's.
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

/// A channel between two protection domains.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    /// Its name.
    pub name: String,
    /// Synchrony and direction.
    pub kind: ChannelKind,
    /// The sending end.
    pub sender: ChannelEnd,
    /// The receiving end.
    pub receiver: ChannelEnd,
    /// What is sent, as written (`via region<T>`), if declared.
    pub payload: Option<TypeRef>,
    /// The shared buffer, if the channel has one.
    pub buffer: Option<Buffer>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A struct, system or program-local.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Fields, in source order.
    pub fields: Vec<Field>,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A struct field.
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    /// Its name.
    pub name: String,
    /// Its type.
    pub ty: TypeRef,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// A system const.
#[derive(Debug, Clone, Serialize)]
pub struct Const {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Its value as written, references resolved.
    pub value: Expr,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A `.fi` program: the implementation of one protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// Imports, in source order.
    pub imports: IdVec<ImportId, Import>,
    /// Program-local structs, in source order.
    pub structs: IdVec<LocalStructId, Struct>,
    /// Global variables, in source order.
    pub globals: IdVec<GlobalId, Global>,
    /// Events, in source order.
    pub events: IdVec<EventId, EventDecl>,
    /// Processes, in source order.
    pub processes: IdVec<ProcId, ProcessDecl>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<Entry>,
}

/// `import "file" as alias;`.
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    /// The alias calls are written through.
    pub alias: String,
    /// The language, from the extension.
    pub lang: ForeignLang,
    /// Whether a C import is a header (separate driver) rather than a file
    /// inlined into the unit.
    pub header: bool,
    /// The path as written, relative to the project.
    pub path: PathBuf,
    /// The file it loaded.
    pub module: ModuleId,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A global variable.
#[derive(Debug, Clone, Serialize)]
pub struct Global {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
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
/// - a declaration of a name already declared, of the same kind;
/// - more protection domains than [`PdId::MAX`] allows;
/// - a hand-built project whose programs and protection domains differ in
///   number;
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
    let ids = mkids::allocate(fiducia, &names, &mut errors);
    let mut env = system::resolve_system(&fiducia.system, &names, &ids, &mut errors);
    let mut rast = Rast::default();
    let pds = &fiducia.system.protection_domains;
    // A project with no program at all is the `.fis` alone, what the data
    // layer is typed from; with programs, the front end binds one per PD,
    // and only a hand-built project can be out of step.
    if !fiducia.programs.is_empty() && fiducia.programs.len() != pds.len() {
        errors.push(Diagnostic::at(
            format!(
                "{} programs for {} protection domains",
                fiducia.programs.len(),
                pds.len()
            ),
            0..0,
            fiducia.system.filename.clone(),
        ));
    }
    for (index, (decl, program)) in pds.iter().zip(&fiducia.programs).enumerate() {
        let pd = PdId::new(index);
        if names.pds.get(decl.name.as_str()) != Some(&pd) {
            // A duplicate declaration, which `Names::new` reported: the
            // name's first declaration has the program.
            continue;
        }
        let (program, body) =
            program::resolve_program(pd, program, &mut env, &names, &mut foreign, &mut errors);
        env.programs.push(program);
        rast.programs.push(body);
    }
    vaddr::allocate(&mut env, &mut errors);
    for module in env.modules.iter() {
        let functions = module.ffi.iter().map(|f| (f.name.as_str(), &f.span));
        // By its on-disk path: the snippet is read from there, wherever
        // the compiler runs.
        let file = module.file.display().to_string();
        reject_duplicates("foreign function", functions, &file, &mut errors);
    }
    check::check(fiducia, &names, &env, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (env, rast, warnings))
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
        // A PD's id is its position, and there are only `PdId::MAX + 1`.
        if let Some(decl) = system.protection_domains.get(PdId::MAX.index() + 1) {
            errors.push(Diagnostic::at(
                format!(
                    "protection domain '{}' is one too many: at most {} protection domains",
                    decl.name,
                    PdId::MAX.index() + 1
                ),
                decl.span.clone(),
                file,
            ));
        }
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
                    file,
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
                file,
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
/// the least program that is a Microkit PD ([`least_program`]).
/// Test support: the least program that is a Microkit PD, for a PD a test
/// gives no source: both entry points bound, the handler receive-headed
/// on `pd`'s IRQ or a channel it receives on, `Skip` when it has neither
/// (the front end then rejects it).
#[cfg(test)]
fn least_program(system: &crate::ast::System, pd: &ProtectionDomainDecl) -> String {
    let head = if let Some(irq) = pd.irq {
        format!("irq?{irq} -> Notified()")
    } else if let Some(ch) = system.channels.iter().find(|c| {
        c.receiver == pd.name || (c.kind == crate::ast::ChannelKind::AsyncBi && c.sender == pd.name)
    }) {
        format!("{}?x -> Notified()", ch.name)
    } else {
        "Skip".to_owned()
    };
    format!(
        "@bind(microkit.init)\nproc Init() {{ Skip; }}\n\
         @bind(microkit.notified)\nproc Notified() {{ {head}; }}\n"
    )
}

#[cfg(test)]
pub(crate) fn ast_of(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
    use crate::parser::{parse_program, parse_system};

    let mut system = parse_system(fis).expect("fis parses");
    system.filename = "test.fis".to_owned();
    let given = programs;
    for pd in &mut system.protection_domains {
        pd.fi = format!("{}.fi", pd.name).into();
    }
    let programs = system
        .protection_domains
        .iter()
        .filter(|_| !given.is_empty())
        .map(|pd| {
            let src = given
                .iter()
                .find(|(name, _)| *name == pd.name)
                .map_or_else(|| least_program(&system, pd), |(_, src)| (*src).to_owned());
            parse_program(&src).expect("fi parses")
        })
        .collect();
    Fiducia { system, programs }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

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
    fn the_sixty_fourth_protection_domain_is_one_too_many() {
        let max = PdId::MAX.index() + 1;
        let pds = |n: usize| {
            (0..n).fold(String::new(), |fis, i| {
                fis + &format!("ProtectionDomain pd{i}({});", 100 + i)
            })
        };
        built(&pds(max), &[]).expect("63 protection domains fit");
        let err = built(&pds(max + 1), &[]).expect_err("the 64th does not");
        let text = err.to_string();
        assert!(
            text.contains(
                "protection domain 'pd63' is one too many: at most 63 protection domains"
            ),
            "{text}"
        );
        assert_eq!(err.0.len(), 1, "{text}");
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
        assert_eq!(env.pds[PdId::new(1)].fi, Path::new("b.fi"));
    }

    #[test]
    fn a_project_out_of_step_with_its_pds_is_rejected() {
        // The front end binds one program per PD; a hand-built project
        // with fewer is an error.
        let mut fiducia = ast_of(
            "ProtectionDomain a(1);\nProtectionDomain b(2);",
            &[("a", ""), ("b", "")],
        );
        fiducia.programs.pop();
        let err = build(&fiducia, ForeignModules::new()).expect_err("one program short");
        assert!(
            err.to_string()
                .contains("1 programs for 2 protection domains"),
            "{err}"
        );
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
