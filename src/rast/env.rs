//! The resolved AST, [`Rast`], and its environment, [`Env`]: the
//! declarations resolution builds and typing changes again ([`Channel`],
//! [`Struct`] and its [`Field`]s, [`Const`], [`LocalVar`]), and [`build`],
//! which builds them from a checked AST. What typing leaves as resolved is
//! `base`'s.
//!
//! [`Env`] holds the system's arenas, each program's locals by its
//! protection domain, and the foreign functions the programs call
//! ([`ForeignFn`], each once). It owns its data: names, spans and
//! signatures are copied, so it outlives the AST and the store of loaded
//! files it was built from.
//!
//! `build` resolves every name (`system.rs` the `.fis`, `program.rs` each
//! `.fi`), rejecting duplicates and validating the system as it goes
//! (`validation.rs`), and lays out the vaddrs (`vaddr.rs`). A
//! declaration's id is its position in the AST: any error fails the build,
//! so on success every declaration was built. A program's id is its
//! protection domain's: `build` walks the PDs and takes each one's `.fi`
//! by name, so a PD without a program, a file naming no PD, and a second
//! file for one PD are each an error.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use serde::Serialize;

use crate::ast::{ArraySize, ChannelKind, MemoryRegionDecl, ProtectionDomainDecl, RawAst, Type};
use crate::base::{
    ArrayLen, Buffer, ChanId, ChannelEnd, Composition, ConstId, FfnId, IdVec, Idx, LocalVarId,
    Mapping, MappingId, MrId, PdId, StructId, TypeRef,
};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::ForeignModules;

use super::data::resolve_data;
use super::program::resolve_program;
use super::system::resolve_system;
use super::validation::{mapped_buffers, shared_buffers};
use super::{mkids, vaddr};
use super::{Bodies, Expr};

/// The resolved AST: the environment and the bodies.
#[derive(Debug, Clone, Serialize)]
pub struct Rast {
    /// Every declaration.
    pub env: Env,
    /// Every program's body.
    pub bodies: Bodies,
}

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
    /// Each program's local variables, by its protection domain: its
    /// PD's state.
    pub locals: IdVec<PdId, LocalVars>,
    /// Every mapping, each in its protection domain, in declaration order:
    /// each channel buffer at its two ends, in channel order, then the
    /// programs' own, in PD order.
    pub mappings: IdVec<MappingId, Mapping>,
    /// Every foreign function some program calls, each once, in the order
    /// its first call resolves.
    pub ffis: IdVec<FfnId, ForeignFn>,
}

/// A foreign function a program calls: its name, and its signature in
/// fic's types as written, lowered from its file's language
/// (`ty::foreign::signature`). The store says where it is
/// ([`ForeignModules::function`]).
#[derive(Debug, Clone, Serialize)]
pub struct ForeignFn {
    /// The symbol name.
    pub name: String,
    /// Parameter types, in order.
    pub params: Vec<TypeRef>,
    /// Result type; `None` for a procedure.
    pub ret: Option<TypeRef>,
    /// Trailing `...` (C only): extra arguments are untyped.
    pub variadic: bool,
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
    /// The shared buffer, if the channel has one.
    pub buffer: Option<Buffer>,
    /// The value a `Sync Chan<T>` carries; `None` for every other channel.
    pub payload: Option<TypeRef>,
    /// Byte span in the `.fis`.
    pub span: Range<usize>,
}

/// A struct.
#[derive(Debug, Clone, Serialize)]
pub struct Struct {
    /// Its name.
    pub name: String,
    /// Packed: no padding, alignment 1.
    pub packed: bool,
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

/// A local variable: the program's, its PD's state.
#[derive(Debug, Clone, Serialize)]
pub struct LocalVar {
    /// Its name.
    pub name: String,
    /// Its declared type.
    pub ty: TypeRef,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A program's local variables, in source order.
pub type LocalVars = IdVec<LocalVarId, LocalVar>;

/// Build the resolved AST of a project the front end has checked on `env`,
/// which holds its data layer ([`build_data`]), over the store of the files
/// its imports loaded, recording in it where each called function is
/// (`ffis`).
///
/// Returns the declarations, the bodies, and the warnings (a body variable
/// shadowing a local, a mapping or a const).
///
/// The system ([`build_system`]), the programs ([`build_programs`]), then
/// the vaddrs ([`lay_out`]), each stage reporting its faults before the
/// next starts.
///
/// # Errors
///
/// - a declaration of a name already declared, of the same kind;
/// - more protection domains than [`PdId::MAX`] allows;
/// - a hand-built project whose programs and protection domains differ in
///   number;
/// - an import whose file was not read;
/// - a Pancake export C cannot call (more than four arguments) or named
///   like a Microkit entry point;
/// - a name that does not resolve;
/// - a call to a foreign function whose signature fic cannot express;
/// - a body variable redeclared in scope;
/// - an assignment to a carrier or a const;
/// - an entry point with parameters.
pub fn build(
    rawast: &RawAst,
    env: Env,
    foreign: &mut ForeignModules,
) -> Result<(Rast, Diagnostics), Diagnostics> {
    let (env, mut warnings) = build_system(rawast, env)?;
    let (rast, more) = build_programs(rawast, env, foreign)?;
    warnings.0.extend(more.0);
    let rast = lay_out(rast)?;
    Ok((rast, warnings))
}

/// Build the environment's data layer, [`build`]'s first stage: the structs and
/// consts resolved, each struct validated, in an environment with no system
/// or program yet. Returns it and its warnings.
///
/// # Errors
///
/// A struct or const declared twice or that does not resolve, a struct's
/// field repeated, a struct containing itself.
pub fn build_data(rawast: &RawAst) -> Result<(Env, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let system = &rawast.system;
    let file = system.filename.as_str();
    let structs = system.structs.iter().map(|s| (s.name.as_str(), &s.span));
    reject_duplicates("struct", structs, file, &mut errors);
    let consts = system.consts.iter().map(|c| (c.name.as_str(), &c.span));
    reject_duplicates("constant", consts, file, &mut errors);
    let names = Names::new(rawast);
    let mut env = Env {
        file: rawast.system.filename.clone(),
        mrs: IdVec::new(),
        pds: IdVec::new(),
        chans: IdVec::new(),
        structs: IdVec::new(),
        consts: IdVec::new(),
        composition: None,
        irq_ids: IdVec::new(),
        locals: IdVec::new(),
        mappings: IdVec::new(),
        ffis: IdVec::new(),
    };
    resolve_data(&rawast.system, &names, &mut env, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (env, warnings))
}

/// Build the system on `env`, which holds the data layer ([`build_data`]):
/// [`build`]'s second stage, its memory regions,
/// protection domains and channels resolved and validated, the channels'
/// ids allocated. Returns it and its warnings.
///
/// # Errors
///
/// A memory region, protection domain or channel declared twice, more
/// protection domains than ids or a PD's channels than its ids, a name
/// that does not resolve, an IRQ claimed twice, a channel rule broken, a
/// buffer region backing two channels.
pub fn build_system(rawast: &RawAst, mut env: Env) -> Result<(Env, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    let system = &rawast.system;
    let file = system.filename.as_str();
    let mrs = system.memory_regions.iter();
    reject_duplicates(
        "memory region",
        mrs.map(|m| (m.name.as_str(), &m.span)),
        file,
        &mut errors,
    );
    let pds = system.protection_domains.iter();
    reject_duplicates(
        "protection domain",
        pds.map(|p| (p.name.as_str(), &p.span)),
        file,
        &mut errors,
    );
    let chans = system.channels.iter().map(|c| (c.name.as_str(), &c.span));
    reject_duplicates("channel", chans, file, &mut errors);
    let names = Names::new(rawast);
    let ids = mkids::allocate(rawast, &names, &mut errors);
    resolve_system(&rawast.system, &names, &ids, &mut env, &mut errors);
    shared_buffers(&env, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (env, warnings))
}

/// Build the resolved AST on `env`, which holds the data layer and the system
/// ([`build_system`]): each program resolved, then the buffers' regions
/// checked against the programs' mappings. Its vaddrs are laid out after
/// ([`lay_out`]).
///
/// # Errors
///
/// As [`build`], for the programs.
pub fn build_programs(
    rawast: &RawAst,
    mut env: Env,
    foreign: &mut ForeignModules,
) -> Result<(Rast, Diagnostics), Diagnostics> {
    let mut errors = Vec::new();
    // A store already resolved against keeps its files and links, never
    // an earlier build's called functions.
    foreign.ffis = IdVec::new();
    let names = Names::new(rawast);
    let bodies = resolve_programs(rawast, &names, &mut env, foreign, &mut errors);
    mapped_buffers(&env, &mut errors);
    let warnings = Diagnostics::warnings(&mut errors);
    Diagnostics::finish(errors, (Rast { env, bodies }, warnings))
}

/// Lay out the vaddrs of `rast`'s mappings, the system's buffers and the
/// programs' own, once [`build_programs`] has them all: each pinned one
/// checked, the rest allocated, none overlapping in its protection domain.
///
/// # Errors
///
/// A pinned vaddr misaligned or out of range, a protection domain out of
/// address space, two mappings overlapping.
pub fn lay_out(mut rast: Rast) -> Result<Rast, Diagnostics> {
    let mut errors = Vec::new();
    vaddr::allocate(&mut rast.env, &mut errors);
    Diagnostics::finish(errors, rast)
}

/// Each PD's program resolved into `env`: its body, its locals and its
/// mappings.
fn resolve_programs(
    rawast: &RawAst,
    names: &Names<'_>,
    env: &mut Env,
    foreign: &mut ForeignModules,
    errors: &mut Vec<Diagnostic>,
) -> Bodies {
    let mut bodies = Bodies::default();
    let pds = &rawast.system.protection_domains;
    // A project with no program at all is the `.fis` alone; with programs,
    // the front end binds one per PD, and only a hand-built project can be
    // out of step.
    if !rawast.programs.is_empty() && rawast.programs.len() != pds.len() {
        errors.push(Diagnostic::at(
            format!(
                "{} programs for {} protection domains",
                rawast.programs.len(),
                pds.len()
            ),
            0..0,
            rawast.system.filename.clone(),
        ));
    }
    for (index, (decl, program)) in pds.iter().zip(&rawast.programs).enumerate() {
        let pd = PdId::new(index);
        if names.pds.get(decl.name.as_str()) != Some(&pd) {
            // A duplicate declaration, which `Names::new` reported: the
            // name's first declaration has the program.
            continue;
        }
        bodies.push(resolve_program(pd, program, env, names, foreign, errors));
    }
    bodies
}

/// The system's names, each to its id: a declaration's position in the
/// AST, the first of a name winning.
pub(super) struct Names<'s> {
    pub mrs: HashMap<&'s str, MrId>,
    pub pds: HashMap<&'s str, PdId>,
    pub chans: HashMap<&'s str, ChanId>,
    /// The channels declared with a buffer.
    pub buffered: HashSet<ChanId>,
    pub structs: HashMap<&'s str, StructId>,
    pub consts: HashMap<&'s str, ConstId>,
}

impl<'s> Names<'s> {
    fn new(rawast: &'s RawAst) -> Self {
        let system = &rawast.system;
        Self {
            mrs: index(system.memory_regions.iter().map(|m| m.name.as_str())),
            pds: index(system.protection_domains.iter().map(|p| p.name.as_str())),
            chans: index(system.channels.iter().map(|c| c.name.as_str())),
            buffered: (system.channels.iter().enumerate())
                .filter(|(_, c)| c.buffer.is_some())
                .map(|(i, _)| ChanId::new(i))
                .collect(),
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

/// Resolve the names in a type: structs and array lengths against the
/// system's.
pub(super) fn type_ref(ty: &Type, names: &Names<'_>) -> Result<TypeRef, String> {
    Ok(match ty {
        Type::Primitive(p) => TypeRef::Prim(*p),
        Type::Struct(name) => match names.structs.get(name.as_str()) {
            Some(&id) => TypeRef::Struct(id),
            None => return Err(format!("struct '{name}' is not declared")),
        },
        Type::Array { elem, size } => TypeRef::Array {
            elem: Box::new(type_ref(elem, names)?),
            len: array_len(size, names)?,
        },
    })
}

/// Resolve a count written as a literal or a const's name: an array's
/// length, a ring's capacity.
pub(super) fn array_len(size: &ArraySize, names: &Names<'_>) -> Result<ArrayLen, String> {
    Ok(match size {
        ArraySize::Lit(n) => ArrayLen::Lit(*n),
        ArraySize::Named(c) => match names.consts.get(c.as_str()) {
            Some(&id) => ArrayLen::Const(id),
            None => return Err(format!("constant '{c}' is not declared")),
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
    let rawast = ast_of(fis, programs);
    let (env, mut warnings) = build_data(&rawast)?;
    let (rast, more) = build(&rawast, env, &mut store(&rawast, modules))?;
    warnings.0.extend(more.0);
    Ok((rast, warnings))
}

/// Test support: each of `modules` read as the imported file `path` from
/// `source`, as [`built_with`] reads them, `ast`'s programs linked to
/// them.
#[cfg(test)]
pub(crate) fn store(rawast: &RawAst, modules: &[(&str, &str)]) -> ForeignModules {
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
    foreign.bind(rawast);
    foreign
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
        let binder = if ch.buffer.is_some() { "x" } else { "" };
        format!("{}?{binder} -> Notified()", ch.name)
    } else {
        "Skip".to_owned()
    };
    format!(
        "@bind(microkit.init)\nproc Init() {{ Skip; }}\n\
         @bind(microkit.notified)\nproc Notified() {{ {head}; }}\n"
    )
}

#[cfg(test)]
pub(crate) fn ast_of(fis: &str, programs: &[(&str, &str)]) -> RawAst {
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
    RawAst { system, programs }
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
        let (Rast { .. }, warnings) = built(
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
        let fi = r#"import "c/a.h" as io;
                    import "c/b.h" as io;
                    Mapping m(buf, "rw");
                    Mapping m(buf, "r");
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
            "import alias 'io' declared more than once",
            "mapping 'm' declared more than once",
            "variable 'counter' declared more than once",
            "event 'tick' declared more than once",
            "process 'Init' declared more than once",
        ] {
            assert!(text.contains(&expected), "missing `{expected}` in {text:?}");
        }
        assert_eq!(duplicates.len(), 5, "{text:?}");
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
    fn programs_are_indexed_by_their_pd() {
        // `b`'s file given first: each program lands at its PD's id.
        let (Rast { env, bodies }, _) = built(
            "ProtectionDomain a(1);\nProtectionDomain b(2);",
            &[("b", "x: int;"), ("a", "")],
        )
        .expect("builds");
        assert_eq!((env.locals.len(), bodies.len()), (2, 2));
        assert!(env.locals[PdId::new(0)].is_empty());
        assert_eq!(env.locals[PdId::new(1)].len(), 1);
        assert_eq!(env.pds[PdId::new(1)].fi, Path::new("b.fi"));
    }

    #[test]
    fn a_project_out_of_step_with_its_pds_is_rejected() {
        // The front end binds one program per PD; a hand-built project
        // with fewer is an error.
        let mut rawast = ast_of(
            "ProtectionDomain a(1);\nProtectionDomain b(2);",
            &[("a", ""), ("b", "")],
        );
        rawast.programs.pop();
        let (env, _) = build_data(&rawast).expect("builds the data layer");
        let err = build(&rawast, env, &mut ForeignModules::new()).expect_err("one program short");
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
