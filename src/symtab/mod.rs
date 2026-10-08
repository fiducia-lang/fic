//! The symbol table: *what does this name denote?*
//!
//! A name-keyed index over a parsed [`Fiducia`](crate::ast::Fiducia),
//! built once by [`pass::symtab::build`](crate::pass::symtab::build)
//! right after every file has been parsed. Passes ask it for the
//! declaration a name refers to; what a pass *computes* about that
//! declaration (vaddrs, sizes, types) stays in the pass's own output.
//! Data structures only — populating and validating them is the pass's job.
//!
//! # Two scopes
//!
//! Fiducia has exactly two persistent scopes, nested once:
//!
//! - the **system scope** — the `.fis` file: memory regions, protection
//!   domains, channels, structs, consts;
//! - one **program scope** per `.fi` file: mappings, variables, events,
//!   processes, and program-local structs.
//!
//! A [`Scope`] view combines a program scope with the system scope it
//! sits inside, so a lookup from a program falls back to the system
//! declarations a `.fi` may reference by name. Binders inside process
//! bodies (receive variables, event carriers, block locals) are not here:
//! checking passes extend a scope transiently as they walk a body.
//!
//! # Names are grouped by kind
//!
//! Each scope holds one [`Namespace`] per declaration kind, so
//! `MemoryRegion a` next to `ProtectionDomain a` is legal — references are
//! disambiguated by position in the grammar. The one rule across scopes is
//! *no shadowing within a kind*: a program-local struct may not reuse a
//! system struct's name (enforced by `pass::symtab` today).
//!
//! # Borrowed, storage hidden
//!
//! Every entry is a `&'s Decl` borrowed from the `Fiducia`, like the other
//! pass outputs. The one generic [`Namespace`] type owns the map; lookups
//! return `Option<&'s Decl>` — a borrow of the AST, not of the table, so a
//! result can be held while the table is mutated. If a consumer ever needs
//! a table that outlives the AST (the agreed `Rc` trigger), only
//! `Namespace`'s internals and the `'s` parameters change.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;

use crate::ast::{
    ChannelDecl, ConstDecl, EvtDecl, Import, MappingDecl, MemoryRegionDecl, ProcessDecl, Program,
    ProtectionDomainDecl, StructDecl, System, VarDecl,
};
use crate::foreign::{ForeignFn, ForeignModule};

/// A named top-level declaration: what a [`Namespace`] needs to index it
/// and what a duplicate diagnostic needs to point at it.
pub trait Decl {
    /// What the kind is called in diagnostics (`"memory region"`, `"process"`, ...).
    const KIND: &'static str;
    /// The declared name.
    fn name(&self) -> &str;
    /// Byte span of the declaration in its file.
    fn span(&self) -> &Range<usize>;
}

macro_rules! impl_decl {
    ($($ty:ty => $name:ident, $kind:literal),* $(,)?) => {
        $(impl Decl for $ty {
            const KIND: &'static str = $kind;
            fn name(&self) -> &str {
                &self.$name
            }
            fn span(&self) -> &Range<usize> {
                &self.span
            }
        })*
    };
}

impl_decl! {
    MemoryRegionDecl => name, "memory region",
    ProtectionDomainDecl => name, "protection domain",
    ChannelDecl => name, "channel",
    StructDecl => name, "struct",
    ConstDecl => name, "constant",
    MappingDecl => name, "mapping",
    VarDecl => var_name, "variable",
    EvtDecl => name, "event",
    ProcessDecl => name, "process",
    ForeignFn => name, "foreign function",
}

/// An import is a declaration of its alias.
impl Decl for Import {
    const KIND: &'static str = "import alias";
    fn name(&self) -> &str {
        self.alias()
    }
    fn span(&self) -> &Range<usize> {
        Import::span(self)
    }
}

/// A later declaration that lost to an earlier one of the same name and
/// kind — what a scope's `declare_all` hands back for the pass to report.
/// Type-erased so clashes from every kind can travel in one list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash<'s> {
    /// The kind's name in diagnostics (`Decl::KIND`).
    pub kind: &'static str,
    /// The clashing name.
    pub name: &'s str,
    /// Byte span of the later declaration.
    pub span: Range<usize>,
}

/// The declarations of one kind in one scope: name → declaration, plus
/// the declarations themselves in source order.
///
/// The first declaration of a name always wins; [`declare`](Self::declare)
/// hands back the earlier one on a clash so the *pass*, not the data
/// type, decides what a collision means.
#[derive(Debug)]
pub struct Namespace<'s, T> {
    decls: &'s [T],
    by_name: HashMap<&'s str, &'s T>,
}

impl<'s, T: Decl> Namespace<'s, T> {
    /// An empty namespace over `decls`; nothing is declared until
    /// [`declare`](Self::declare) / [`declare_all`](Self::declare_all).
    pub(crate) fn new(decls: &'s [T]) -> Self {
        Self {
            decls,
            by_name: HashMap::with_capacity(decls.len()),
        }
    }

    /// Declare `decl`; returns the earlier declaration if its name is taken.
    pub(crate) fn declare(&mut self, decl: &'s T) -> Option<&'s T> {
        match self.by_name.entry(decl.name()) {
            Entry::Occupied(taken) => Some(*taken.get()),
            Entry::Vacant(slot) => {
                slot.insert(decl);
                None
            }
        }
    }

    /// Declare every declaration in source order; returns the later
    /// duplicates (those that lost to an earlier declaration of the same
    /// name) as [`Clash`]es, in source order.
    pub(crate) fn declare_all(&mut self) -> Vec<Clash<'s>> {
        let decls = self.decls;
        decls
            .iter()
            .filter(|&decl| self.declare(decl).is_some())
            .map(|decl| Clash {
                kind: T::KIND,
                name: decl.name(),
                span: decl.span().clone(),
            })
            .collect()
    }

    /// The declaration called `name`.
    pub fn get(&self, name: &str) -> Option<&'s T> {
        self.by_name.get(name).copied()
    }

    /// Whether a declaration called `name` exists.
    pub fn contains(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    /// Every declaration in source order (duplicates included — this is
    /// the AST's own list, not the map).
    pub fn iter(&self) -> impl Iterator<Item = &'s T> {
        self.decls.iter()
    }

    /// Number of declarations in source, duplicates included.
    pub fn len(&self) -> usize {
        self.decls.len()
    }

    /// Whether the source declares nothing of this kind.
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }
}

/// The system scope: every top-level declaration of the `.fis` file.
#[derive(Debug)]
pub struct SystemScope<'s> {
    system: &'s System,
    /// Memory regions.
    pub mrs: Namespace<'s, MemoryRegionDecl>,
    /// Protection domains.
    pub pds: Namespace<'s, ProtectionDomainDecl>,
    /// Channels.
    pub chans: Namespace<'s, ChannelDecl>,
    /// System structs.
    pub structs: Namespace<'s, StructDecl>,
    /// System consts.
    pub consts: Namespace<'s, ConstDecl>,
}

impl<'s> SystemScope<'s> {
    /// Empty namespaces over `system`; the build pass fills them.
    pub(crate) fn new(system: &'s System) -> Self {
        Self {
            system,
            mrs: Namespace::new(&system.memory_regions),
            pds: Namespace::new(&system.protection_domains),
            chans: Namespace::new(&system.channels),
            structs: Namespace::new(&system.structs),
            consts: Namespace::new(&system.consts),
        }
    }

    /// The `.fis` AST this scope indexes.
    pub fn ast(&self) -> &'s System {
        self.system
    }
}

/// One program scope: the top-level declarations of a single `.fi` file.
#[derive(Debug)]
pub struct ProgramScope<'s> {
    program: &'s Program,
    pd: Option<&'s ProtectionDomainDecl>,
    /// Imports, by alias. What an alias denotes beyond its file is in the
    /// table's foreign scopes — see [`Scope::foreign`].
    pub imports: Namespace<'s, Import>,
    /// Memory mappings.
    pub mappings: Namespace<'s, MappingDecl>,
    /// Global variables.
    pub vars: Namespace<'s, VarDecl>,
    /// Named events.
    pub events: Namespace<'s, EvtDecl>,
    /// Processes.
    pub processes: Namespace<'s, ProcessDecl>,
    /// Program-local structs (system structs live in the system scope;
    /// [`Scope::struct_decl`] looks in both).
    pub structs: Namespace<'s, StructDecl>,
}

impl<'s> ProgramScope<'s> {
    /// Empty namespaces over `program`, implementing `pd` (`None` when no
    /// system PD matches the file — reporting that is `resolve`'s job).
    pub(crate) fn new(program: &'s Program, pd: Option<&'s ProtectionDomainDecl>) -> Self {
        Self {
            program,
            pd,
            imports: Namespace::new(&program.imports),
            mappings: Namespace::new(&program.mappings),
            vars: Namespace::new(&program.vars),
            events: Namespace::new(&program.events),
            processes: Namespace::new(&program.processes),
            structs: Namespace::new(&program.structs),
        }
    }

    /// The `.fi` AST this scope indexes.
    pub fn ast(&self) -> &'s Program {
        self.program
    }

    /// The protection domain this program implements, if the system
    /// declares one with the file's name.
    pub fn own_pd(&self) -> Option<&'s ProtectionDomainDecl> {
        self.pd
    }
}

/// `declare_all()` for a scope: every namespace in turn, in the listed
/// order, collecting every kind's clashes into one list. Each kind's
/// behaviour comes from its `Decl` implementation (`KIND`, `name`, `span`).
macro_rules! declare_all_namespaces {
    ($scope:ident { $($ns:ident),* $(,)? }) => {
        impl<'s> $scope<'s> {
            /// Declare every namespace of this scope in source order;
            /// returns every later duplicate of every kind.
            pub(crate) fn declare_all(&mut self) -> Vec<Clash<'s>> {
                let mut clashes = Vec::new();
                $(clashes.extend(self.$ns.declare_all());)*
                clashes
            }
        }
    };
}

declare_all_namespaces!(SystemScope {
    structs,
    consts,
    mrs,
    pds,
    chans
});
declare_all_namespaces!(ProgramScope {
    imports,
    structs,
    mappings,
    vars,
    events,
    processes
});

/// One imported file's exported functions, by name (#349). Shared by every
/// program importing that path.
#[derive(Debug)]
pub struct ForeignScope<'s> {
    module: &'s ForeignModule,
    /// Exported functions.
    pub ffi: Namespace<'s, ForeignFn>,
}

impl<'s> ForeignScope<'s> {
    /// The module this scope indexes.
    pub fn module(&self) -> &'s ForeignModule {
        self.module
    }

    /// Whether fic has read this file's declarations. `false` for languages
    /// without a reader yet: the alias resolves, the functions are unknown,
    /// so call sites must not be checked against `ffi`.
    pub fn complete(&self) -> bool {
        self.module.complete
    }
}

/// A program scope viewed inside its system scope. Local kinds are on
/// [`program()`](Self::program), system kinds on [`system()`](Self::system);
/// the methods here are the lookups that consult more than one scope.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a, 's> {
    system: &'a SystemScope<'s>,
    program: &'a ProgramScope<'s>,
    foreign: &'a HashMap<&'s Path, ForeignScope<'s>>,
}

impl<'a, 's> Scope<'a, 's> {
    /// The import declared under `alias` in this program.
    pub fn import(&self, alias: &str) -> Option<&'s Import> {
        self.program.imports.get(alias)
    }

    /// The foreign scope behind `alias`: the imported file's functions.
    pub fn foreign_scope(&self, alias: &str) -> Option<&'a ForeignScope<'s>> {
        self.foreign.get(self.import(alias)?.resolved()?)
    }

    /// The foreign function `alias.name` denotes — alias → imported file →
    /// exported function.
    pub fn foreign(&self, alias: &str, name: &str) -> Option<&'s ForeignFn> {
        self.foreign_scope(alias)?.ffi.get(name)
    }

    /// The enclosing system scope.
    pub fn system(&self) -> &'a SystemScope<'s> {
        self.system
    }

    /// The program scope itself.
    pub fn program(&self) -> &'a ProgramScope<'s> {
        self.program
    }

    /// The struct called `name`: program-local first, then the system.
    pub fn struct_decl(&self, name: &str) -> Option<&'s StructDecl> {
        self.program
            .structs
            .get(name)
            .or_else(|| self.system.structs.get(name))
    }
}

/// The whole project's symbol table: the system scope plus one program
/// scope per `.fi` file, keyed by the protection domain the file implements.
#[derive(Debug)]
pub struct SymbolTable<'s> {
    system: SystemScope<'s>,
    programs: HashMap<&'s str, ProgramScope<'s>>,
    /// Program names in insertion (file discovery) order, so
    /// [`programs`](Self::programs) is deterministic.
    program_order: Vec<&'s str>,
    /// One scope per imported file, keyed by the path as written.
    foreign: HashMap<&'s Path, ForeignScope<'s>>,
}

impl<'s> SymbolTable<'s> {
    /// A table with a populated system scope and no programs yet.
    pub(crate) fn new(system: SystemScope<'s>) -> Self {
        Self {
            system,
            programs: HashMap::new(),
            program_order: Vec::new(),
            foreign: HashMap::new(),
        }
    }

    /// Index an imported file's exported functions; returns the clashes
    /// among them (a reader already keeps the first declaration of a name,
    /// so this is normally empty). A second module for the same path is
    /// ignored — `main::parse` reads each path once.
    pub(crate) fn declare_foreign(&mut self, module: &'s ForeignModule) -> Vec<Clash<'s>> {
        let mut ffi = Namespace::new(&module.ffi);
        let clashes = ffi.declare_all();
        self.foreign
            .entry(module.path.as_path())
            .or_insert(ForeignScope { module, ffi });
        clashes
    }

    /// The exported functions of the imported file at `path`.
    pub fn foreign(&self, path: &Path) -> Option<&ForeignScope<'s>> {
        self.foreign.get(path)
    }

    /// Add a program scope under `pd_name`; returns the rejected `scope`
    /// if a program of that name is already present (impossible for one
    /// directory of `.fi` files, whose stems are unique, but kept for
    /// symmetry with [`Namespace::declare`]).
    pub(crate) fn declare_program(
        &mut self,
        pd_name: &'s str,
        scope: ProgramScope<'s>,
    ) -> Option<ProgramScope<'s>> {
        match self.programs.entry(pd_name) {
            Entry::Occupied(_) => Some(scope),
            Entry::Vacant(slot) => {
                slot.insert(scope);
                self.program_order.push(pd_name);
                None
            }
        }
    }

    /// The system scope.
    pub fn system(&self) -> &SystemScope<'s> {
        &self.system
    }

    /// The program scope implementing protection domain `pd_name`.
    pub fn program(&self, pd_name: &str) -> Option<&ProgramScope<'s>> {
        self.programs.get(pd_name)
    }

    /// The program implementing `pd_name`, viewed inside the system scope.
    pub fn scope(&self, pd_name: &str) -> Option<Scope<'_, 's>> {
        self.programs.get(pd_name).map(|program| Scope {
            system: &self.system,
            program,
            foreign: &self.foreign,
        })
    }

    /// Every program as `(pd_name, scope)`, in file-discovery order.
    pub fn programs(&self) -> impl Iterator<Item = (&'s str, Scope<'_, 's>)> {
        self.program_order.iter().map(move |&name| {
            let program = &self.programs[name];
            (
                name,
                Scope {
                    system: &self.system,
                    program,
                    foreign: &self.foreign,
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_program, parse_system};

    const FIS: &str = "
        struct Slot { tag: byte; }
        const N: uint32 = 4;
        MemoryRegion buf(0x1000);
        ProtectionDomain client(100);
        ProtectionDomain server(200);
        Chan link = client <-> server;
    ";

    const FI: &str = r#"
        struct Local { x: byte; }
        Mapping m(buf, "rw");
        counter: uint32;
        evt tick: counter = counter + 1;
        proc Init() { Skip; }
    "#;

    fn fill_system(system: &System) -> SystemScope<'_> {
        let mut scope = SystemScope::new(system);
        assert!(scope.declare_all().is_empty());
        scope
    }

    fn fill_program<'s>(
        program: &'s Program,
        pd: Option<&'s ProtectionDomainDecl>,
    ) -> ProgramScope<'s> {
        let mut scope = ProgramScope::new(program, pd);
        assert!(scope.declare_all().is_empty());
        scope
    }

    #[test]
    fn system_scope_resolves_every_kind() {
        let system = parse_system(FIS).unwrap();
        let scope = fill_system(&system);

        assert_eq!(scope.mrs.get("buf").map(|d| d.name.as_str()), Some("buf"));
        assert_eq!(scope.pds.get("server").map(|d| d.priority), Some(200));
        assert_eq!(
            scope.chans.get("link").map(|d| d.sender.as_str()),
            Some("client")
        );
        assert!(scope.structs.contains("Slot"));
        assert!(scope.consts.contains("N"));

        // Names are grouped by kind: `buf` is a region, not a PD.
        assert!(scope.pds.get("buf").is_none());
        assert!(scope.mrs.get("nonexistent").is_none());
    }

    #[test]
    fn namespace_keeps_first_and_hands_back_later_duplicates() {
        let system = parse_system(
            "ProtectionDomain a(100);
             ProtectionDomain a(101);
             ProtectionDomain b(102);
             ProtectionDomain a(103);",
        )
        .unwrap();
        let mut pds = Namespace::new(&system.protection_domains);

        let duplicates = pds.declare_all();
        let rejected: Vec<(&str, usize)> =
            duplicates.iter().map(|c| (c.name, c.span.start)).collect();
        let second = system.protection_domains[1].span.start;
        let fourth = system.protection_domains[3].span.start;
        assert_eq!(
            rejected,
            [("a", second), ("a", fourth)],
            "later `a`s lose, in source order"
        );
        assert!(duplicates.iter().all(|c| c.kind == "protection domain"));
        assert_eq!(pds.get("a").map(|d| d.priority), Some(100));
        assert!(pds.contains("b"));

        // Single declare reports the earlier holder too.
        let earlier = pds.declare(&system.protection_domains[3]);
        assert_eq!(earlier.map(|d| d.priority), Some(100));

        // Source-order iteration and length see the AST list, duplicates included.
        assert_eq!(pds.len(), 4);
        let order: Vec<&str> = pds.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(order, ["a", "a", "b", "a"]);
    }

    #[test]
    fn scope_declare_all_collects_every_kind() {
        let system = parse_system(
            "struct S { a: byte; }
             struct S { b: byte; }
             MemoryRegion buf(0x1000);
             MemoryRegion buf(0x2000);
             ProtectionDomain p(100);",
        )
        .unwrap();
        let mut scope = SystemScope::new(&system);
        let kinds: Vec<&str> = scope.declare_all().iter().map(|c| c.kind).collect();
        assert_eq!(kinds, ["struct", "memory region"]);
        assert!(scope.pds.contains("p"));
    }

    #[test]
    fn iteration_follows_declaration_order() {
        let system = parse_system(FIS).unwrap();
        let scope = fill_system(&system);
        let names: Vec<&str> = scope.pds.iter().map(|pd| pd.name.as_str()).collect();
        assert_eq!(names, ["client", "server"]);
    }

    #[test]
    fn scope_view_falls_back_to_system_for_structs() {
        let system = parse_system(FIS).unwrap();
        let program = parse_program(FI).unwrap();
        let mut table = SymbolTable::new(fill_system(&system));
        let pd = table.system().pds.get("client");
        assert!(table
            .declare_program("client", fill_program(&program, pd))
            .is_none());

        let scope = table.scope("client").expect("program registered");
        assert_eq!(
            scope.program().own_pd().map(|d| d.name.as_str()),
            Some("client")
        );

        // Local kinds on the program scope.
        assert!(scope.program().mappings.contains("m"));
        assert!(scope.program().vars.contains("counter"));
        assert!(scope.program().events.contains("tick"));
        assert!(scope.program().processes.contains("Init"));

        // Local struct first, then system struct; program scope alone
        // never sees system structs.
        assert!(scope.struct_decl("Local").is_some());
        assert!(scope.struct_decl("Slot").is_some());
        assert!(!scope.program().structs.contains("Slot"));

        // System kinds a `.fi` names, via the system scope.
        assert!(scope.system().mrs.contains("buf"));
        assert!(scope.system().chans.contains("link"));
        assert!(scope.system().consts.contains("N"));

        assert!(table.scope("nonexistent").is_none());
    }

    #[test]
    fn programs_iterate_in_insertion_order() {
        let system = parse_system(FIS).unwrap();
        let program = parse_program("").unwrap();
        let mut table = SymbolTable::new(fill_system(&system));
        for name in ["server", "client"] {
            let pd = table.system().pds.get(name);
            assert!(table
                .declare_program(name, ProgramScope::new(&program, pd))
                .is_none());
        }
        let order: Vec<&str> = table.programs().map(|(name, _)| name).collect();
        assert_eq!(order, ["server", "client"]);

        // A second program under a taken name is handed back, not stored.
        assert!(table
            .declare_program("client", ProgramScope::new(&program, None))
            .is_some());
        assert_eq!(table.programs().count(), 2);
    }

    #[test]
    fn imports_and_foreign_functions_resolve_through_the_alias() {
        use crate::foreign::ForeignLang;
        use crate::parser::parse_foreign;
        use std::path::PathBuf;

        let system = parse_system(FIS).unwrap();
        let mut program = parse_program(
            r#"import "c/util.h" as util;
               import "driver.rs" as drv;
               proc Init() { Skip; }"#,
        )
        .unwrap();
        program.resolve_imports_as_written();
        let util = parse_foreign(
            "void put8(uint8_t x);\nstatic void hidden(void);",
            Path::new("c/util.h"),
            PathBuf::from("c/util.h"),
            ForeignLang::C,
            &[],
        )
        .expect("libclang must be installed to run these tests");
        let drv = parse_foreign(
            "",
            Path::new("driver.rs"),
            PathBuf::from("driver.rs"),
            ForeignLang::Rust,
            &[],
        )
        .unwrap();

        let mut table = SymbolTable::new(fill_system(&system));
        let pd = table.system().pds.get("client");
        assert!(table
            .declare_program("client", fill_program(&program, pd))
            .is_none());
        assert!(table.declare_foreign(&util).is_empty());
        assert!(table.declare_foreign(&drv).is_empty());

        let scope = table.scope("client").unwrap();
        // Alias → import declaration.
        assert!(scope.import("util").is_some());
        assert!(scope.import("nope").is_none());
        // Alias → file → exported function.
        let put8 = scope.foreign("util", "put8").expect("exported");
        assert_eq!(put8.params.len(), 1);
        assert!(
            scope.foreign("util", "hidden").is_none(),
            "static is not exported"
        );
        assert!(scope.foreign("nope", "put8").is_none());
        // A language without a reader: alias resolves, functions unknown.
        let rs = scope.foreign_scope("drv").expect("module registered");
        assert!(!rs.complete());
        assert!(scope.foreign("drv", "anything").is_none());
        // The file's scope is also reachable by path from the table.
        assert!(table.foreign(std::path::Path::new("c/util.h")).is_some());
    }
}
