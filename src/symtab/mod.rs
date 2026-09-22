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
//! Each scope holds one map per declaration kind, so `MemoryRegion a`
//! next to `ProtectionDomain a` is legal — references are disambiguated
//! by position in the grammar. The one rule across scopes is *no
//! shadowing within a kind*: a program-local struct may not reuse a
//! system struct's name (enforced by `pass::data` today).
//!
//! # Borrowed, accessor-only
//!
//! Every entry is a `&'s Decl` borrowed from the `Fiducia`, like the other
//! pass outputs. Storage is private; lookups go through methods returning
//! `Option<&'s Decl>` — a borrow of the AST, not of the table, so a
//! result can be held while the table is mutated — and callers never see
//! the map. If a consumer ever needs a table that outlives the AST (the
//! agreed `Rc` trigger), only this module's internals and the `'s`
//! parameters change.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use crate::ast::{
    ChannelDecl, ConstDecl, EvtDecl, MappingDecl, MemoryRegionDecl, ProcessDecl, Program,
    ProtectionDomainDecl, StructDecl, System, VarDecl,
};

/// Insert `decl` under `name` unless the name is taken; returns the
/// declaration already holding the name, so the caller decides what a
/// collision means. The first declaration always wins.
fn declare<'s, T>(map: &mut HashMap<&'s str, &'s T>, name: &'s str, decl: &'s T) -> Option<&'s T> {
    match map.entry(name) {
        Entry::Occupied(taken) => Some(*taken.get()),
        Entry::Vacant(slot) => {
            slot.insert(decl);
            None
        }
    }
}

/// The system scope: every top-level declaration of the `.fis` file.
#[derive(Debug)]
pub struct SystemScope<'s> {
    system: &'s System,
    mrs: HashMap<&'s str, &'s MemoryRegionDecl>,
    pds: HashMap<&'s str, &'s ProtectionDomainDecl>,
    chans: HashMap<&'s str, &'s ChannelDecl>,
    structs: HashMap<&'s str, &'s StructDecl>,
    consts: HashMap<&'s str, &'s ConstDecl>,
}

impl<'s> SystemScope<'s> {
    /// An empty scope over `system`; the build pass fills it.
    pub(crate) fn new(system: &'s System) -> Self {
        Self {
            system,
            mrs: HashMap::new(),
            pds: HashMap::new(),
            chans: HashMap::new(),
            structs: HashMap::new(),
            consts: HashMap::new(),
        }
    }

    /// Declare a memory region; returns the earlier declaration on a clash.
    pub(crate) fn declare_mr(
        &mut self,
        decl: &'s MemoryRegionDecl,
    ) -> Option<&'s MemoryRegionDecl> {
        declare(&mut self.mrs, &decl.name, decl)
    }

    /// Declare a protection domain; returns the earlier declaration on a clash.
    pub(crate) fn declare_pd(
        &mut self,
        decl: &'s ProtectionDomainDecl,
    ) -> Option<&'s ProtectionDomainDecl> {
        declare(&mut self.pds, &decl.name, decl)
    }

    /// Declare a channel; returns the earlier declaration on a clash.
    pub(crate) fn declare_chan(&mut self, decl: &'s ChannelDecl) -> Option<&'s ChannelDecl> {
        declare(&mut self.chans, &decl.name, decl)
    }

    /// Declare a struct; returns the earlier declaration on a clash.
    pub(crate) fn declare_struct(&mut self, decl: &'s StructDecl) -> Option<&'s StructDecl> {
        declare(&mut self.structs, &decl.name, decl)
    }

    /// Declare a const; returns the earlier declaration on a clash.
    pub(crate) fn declare_const(&mut self, decl: &'s ConstDecl) -> Option<&'s ConstDecl> {
        declare(&mut self.consts, &decl.name, decl)
    }

    /// The `.fis` AST this scope indexes.
    pub fn ast(&self) -> &'s System {
        self.system
    }

    /// The memory region called `name`.
    pub fn mr(&self, name: &str) -> Option<&'s MemoryRegionDecl> {
        self.mrs.get(name).copied()
    }

    /// The protection domain called `name`.
    pub fn pd(&self, name: &str) -> Option<&'s ProtectionDomainDecl> {
        self.pds.get(name).copied()
    }

    /// The channel called `name`.
    pub fn chan(&self, name: &str) -> Option<&'s ChannelDecl> {
        self.chans.get(name).copied()
    }

    /// The system struct called `name`.
    pub fn struct_decl(&self, name: &str) -> Option<&'s StructDecl> {
        self.structs.get(name).copied()
    }

    /// The system const called `name`.
    pub fn const_decl(&self, name: &str) -> Option<&'s ConstDecl> {
        self.consts.get(name).copied()
    }

    /// Memory regions in declaration order.
    pub fn mrs(&self) -> impl Iterator<Item = &'s MemoryRegionDecl> {
        self.system.memory_regions.iter()
    }

    /// Protection domains in declaration order.
    pub fn pds(&self) -> impl Iterator<Item = &'s ProtectionDomainDecl> {
        self.system.protection_domains.iter()
    }

    /// Channels in declaration order.
    pub fn chans(&self) -> impl Iterator<Item = &'s ChannelDecl> {
        self.system.channels.iter()
    }

    /// System structs in declaration order.
    pub fn structs(&self) -> impl Iterator<Item = &'s StructDecl> {
        self.system.structs.iter()
    }

    /// System consts in declaration order.
    pub fn consts(&self) -> impl Iterator<Item = &'s ConstDecl> {
        self.system.consts.iter()
    }
}

/// One program scope: the top-level declarations of a single `.fi` file.
#[derive(Debug)]
pub struct ProgramScope<'s> {
    program: &'s Program,
    pd: Option<&'s ProtectionDomainDecl>,
    mappings: HashMap<&'s str, &'s MappingDecl>,
    vars: HashMap<&'s str, &'s VarDecl>,
    events: HashMap<&'s str, &'s EvtDecl>,
    processes: HashMap<&'s str, &'s ProcessDecl>,
    structs: HashMap<&'s str, &'s StructDecl>,
}

impl<'s> ProgramScope<'s> {
    /// An empty scope over `program`, implementing `pd` (`None` when no
    /// system PD matches the file — reporting that is `resolve`'s job).
    pub(crate) fn new(program: &'s Program, pd: Option<&'s ProtectionDomainDecl>) -> Self {
        Self {
            program,
            pd,
            mappings: HashMap::new(),
            vars: HashMap::new(),
            events: HashMap::new(),
            processes: HashMap::new(),
            structs: HashMap::new(),
        }
    }

    /// Declare a mapping; returns the earlier declaration on a clash.
    pub(crate) fn declare_mapping(&mut self, decl: &'s MappingDecl) -> Option<&'s MappingDecl> {
        declare(&mut self.mappings, &decl.name, decl)
    }

    /// Declare a global variable; returns the earlier declaration on a clash.
    pub(crate) fn declare_var(&mut self, decl: &'s VarDecl) -> Option<&'s VarDecl> {
        declare(&mut self.vars, &decl.var_name, decl)
    }

    /// Declare an event; returns the earlier declaration on a clash.
    pub(crate) fn declare_event(&mut self, decl: &'s EvtDecl) -> Option<&'s EvtDecl> {
        declare(&mut self.events, &decl.name, decl)
    }

    /// Declare a process; returns the earlier declaration on a clash.
    pub(crate) fn declare_process(&mut self, decl: &'s ProcessDecl) -> Option<&'s ProcessDecl> {
        declare(&mut self.processes, &decl.name, decl)
    }

    /// Declare a program-local struct; returns the earlier declaration on a clash.
    pub(crate) fn declare_struct(&mut self, decl: &'s StructDecl) -> Option<&'s StructDecl> {
        declare(&mut self.structs, &decl.name, decl)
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

    /// The mapping called `name`.
    pub fn mapping(&self, name: &str) -> Option<&'s MappingDecl> {
        self.mappings.get(name).copied()
    }

    /// The global variable called `name`.
    pub fn var(&self, name: &str) -> Option<&'s VarDecl> {
        self.vars.get(name).copied()
    }

    /// The event called `name`.
    pub fn event(&self, name: &str) -> Option<&'s EvtDecl> {
        self.events.get(name).copied()
    }

    /// The process called `name`.
    pub fn process(&self, name: &str) -> Option<&'s ProcessDecl> {
        self.processes.get(name).copied()
    }

    /// The program-local struct called `name` (system structs are not
    /// consulted — use [`Scope::struct_decl`] for the fallback).
    pub fn struct_decl(&self, name: &str) -> Option<&'s StructDecl> {
        self.structs.get(name).copied()
    }

    /// Mappings in declaration order.
    pub fn mappings(&self) -> impl Iterator<Item = &'s MappingDecl> {
        self.program.mappings.iter()
    }

    /// Global variables in declaration order.
    pub fn vars(&self) -> impl Iterator<Item = &'s VarDecl> {
        self.program.vars.iter()
    }

    /// Events in declaration order.
    pub fn events(&self) -> impl Iterator<Item = &'s EvtDecl> {
        self.program.events.iter()
    }

    /// Processes in declaration order.
    pub fn processes(&self) -> impl Iterator<Item = &'s ProcessDecl> {
        self.program.processes.iter()
    }

    /// Program-local structs in declaration order.
    pub fn structs(&self) -> impl Iterator<Item = &'s StructDecl> {
        self.program.structs.iter()
    }
}

/// A program scope viewed inside its system scope: local lookups plus the
/// system kinds a `.fi` references by name.
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a, 's> {
    system: &'a SystemScope<'s>,
    program: &'a ProgramScope<'s>,
}

impl<'a, 's> Scope<'a, 's> {
    /// The enclosing system scope.
    pub fn system(&self) -> &'a SystemScope<'s> {
        self.system
    }

    /// The program scope itself.
    pub fn program(&self) -> &'a ProgramScope<'s> {
        self.program
    }

    /// The mapping called `name` in this program.
    pub fn mapping(&self, name: &str) -> Option<&'s MappingDecl> {
        self.program.mapping(name)
    }

    /// The global variable called `name` in this program.
    pub fn var(&self, name: &str) -> Option<&'s VarDecl> {
        self.program.var(name)
    }

    /// The event called `name` in this program.
    pub fn event(&self, name: &str) -> Option<&'s EvtDecl> {
        self.program.event(name)
    }

    /// The process called `name` in this program.
    pub fn process(&self, name: &str) -> Option<&'s ProcessDecl> {
        self.program.process(name)
    }

    /// The struct called `name`: program-local first, then the system.
    pub fn struct_decl(&self, name: &str) -> Option<&'s StructDecl> {
        self.program
            .struct_decl(name)
            .or_else(|| self.system.struct_decl(name))
    }

    /// The system const called `name`.
    pub fn const_decl(&self, name: &str) -> Option<&'s ConstDecl> {
        self.system.const_decl(name)
    }

    /// The memory region called `name` (mapped by `Mapping m(name, ..)`).
    pub fn mr(&self, name: &str) -> Option<&'s MemoryRegionDecl> {
        self.system.mr(name)
    }

    /// The channel called `name` (used by `name!e` / `name?x`).
    pub fn chan(&self, name: &str) -> Option<&'s ChannelDecl> {
        self.system.chan(name)
    }

    /// The protection domain called `name`.
    pub fn pd(&self, name: &str) -> Option<&'s ProtectionDomainDecl> {
        self.system.pd(name)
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
}

impl<'s> SymbolTable<'s> {
    /// A table with a populated system scope and no programs yet.
    pub(crate) fn new(system: SystemScope<'s>) -> Self {
        Self {
            system,
            programs: HashMap::new(),
            program_order: Vec::new(),
        }
    }

    /// Add a program scope under `pd_name`; returns the rejected `scope`
    /// if a program of that name is already present (impossible for one
    /// directory of `.fi` files, whose stems are unique, but kept for
    /// symmetry with the other `declare_*` helpers).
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
        })
    }

    /// Every program as `(pd_name, scope)`, in file-discovery order.
    pub fn programs(&self) -> impl Iterator<Item = (&str, Scope<'_, 's>)> {
        self.program_order.iter().map(move |&name| {
            let program = &self.programs[name];
            (
                name,
                Scope {
                    system: &self.system,
                    program,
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
        for s in &system.structs {
            assert!(scope.declare_struct(s).is_none());
        }
        for c in &system.consts {
            assert!(scope.declare_const(c).is_none());
        }
        for mr in &system.memory_regions {
            assert!(scope.declare_mr(mr).is_none());
        }
        for pd in &system.protection_domains {
            assert!(scope.declare_pd(pd).is_none());
        }
        for ch in &system.channels {
            assert!(scope.declare_chan(ch).is_none());
        }
        scope
    }

    fn fill_program<'s>(
        program: &'s Program,
        pd: Option<&'s ProtectionDomainDecl>,
    ) -> ProgramScope<'s> {
        let mut scope = ProgramScope::new(program, pd);
        for s in &program.structs {
            assert!(scope.declare_struct(s).is_none());
        }
        for m in &program.mappings {
            assert!(scope.declare_mapping(m).is_none());
        }
        for v in &program.vars {
            assert!(scope.declare_var(v).is_none());
        }
        for e in &program.events {
            assert!(scope.declare_event(e).is_none());
        }
        for p in &program.processes {
            assert!(scope.declare_process(p).is_none());
        }
        scope
    }

    #[test]
    fn system_scope_resolves_every_kind() {
        let system = parse_system(FIS).unwrap();
        let scope = fill_system(&system);

        assert_eq!(scope.mr("buf").map(|d| d.name.as_str()), Some("buf"));
        assert_eq!(scope.pd("server").map(|d| d.priority), Some(200));
        assert_eq!(
            scope.chan("link").map(|d| d.sender.as_str()),
            Some("client")
        );
        assert!(scope.struct_decl("Slot").is_some());
        assert!(scope.const_decl("N").is_some());

        // Names are grouped by kind: `buf` is a region, not a PD.
        assert!(scope.pd("buf").is_none());
        assert!(scope.mr("nonexistent").is_none());
    }

    #[test]
    fn declare_keeps_first_and_returns_earlier_on_clash() {
        let system = parse_system(
            "ProtectionDomain a(100);
             ProtectionDomain a(101);",
        )
        .unwrap();
        let mut scope = SystemScope::new(&system);
        assert!(scope.declare_pd(&system.protection_domains[0]).is_none());
        let earlier = scope.declare_pd(&system.protection_domains[1]);
        assert_eq!(earlier.map(|d| d.priority), Some(100));
        assert_eq!(scope.pd("a").map(|d| d.priority), Some(100));
    }

    #[test]
    fn iteration_follows_declaration_order() {
        let system = parse_system(FIS).unwrap();
        let scope = fill_system(&system);
        let names: Vec<&str> = scope.pds().map(|pd| pd.name.as_str()).collect();
        assert_eq!(names, ["client", "server"]);
    }

    #[test]
    fn scope_view_falls_back_to_system_for_structs_and_regions() {
        let system = parse_system(FIS).unwrap();
        let program = parse_program(FI).unwrap();
        let mut table = SymbolTable::new(fill_system(&system));
        let pd = table.system().pd("client");
        assert!(table
            .declare_program("client", fill_program(&program, pd))
            .is_none());

        let scope = table.scope("client").expect("program registered");
        assert_eq!(
            scope.program().own_pd().map(|d| d.name.as_str()),
            Some("client")
        );

        // Local kinds.
        assert!(scope.mapping("m").is_some());
        assert!(scope.var("counter").is_some());
        assert!(scope.event("tick").is_some());
        assert!(scope.process("Init").is_some());

        // Local struct first, then system struct; program scope alone
        // never sees system structs.
        assert!(scope.struct_decl("Local").is_some());
        assert!(scope.struct_decl("Slot").is_some());
        assert!(scope.program().struct_decl("Slot").is_none());

        // System kinds a `.fi` names.
        assert!(scope.mr("buf").is_some());
        assert!(scope.chan("link").is_some());
        assert!(scope.const_decl("N").is_some());
        assert!(scope.pd("server").is_some());

        assert!(table.scope("nonexistent").is_none());
    }

    #[test]
    fn programs_iterate_in_insertion_order() {
        let system = parse_system(FIS).unwrap();
        let program = parse_program("").unwrap();
        let mut table = SymbolTable::new(fill_system(&system));
        for name in ["server", "client"] {
            let pd = table.system().pd(name);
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
}
