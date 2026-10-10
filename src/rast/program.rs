//! One `.fi` program, resolved: its imports, local structs, mappings,
//! globals, events, processes and entry points, each in its own arena.
//!
//! A program's items are reachable only from that program, so their ids
//! index the program's arenas and need no PD beside them. Events and
//! processes each own the table of their body's variables (`body.rs`).

use std::ops::Range;

use serde::Serialize;

use crate::ast::{Permission, SecurityLabel};
use crate::foreign::ForeignLang;

use super::id::{
    EventId, GlobalId, IdVec, ImportId, LocalId, LocalStructId, MappingId, ModuleId, MrId, PdId,
    ProcId,
};
use super::{Local, Proc, Stmt, Struct, TypeRef};

/// A `.fi` program: the implementation of one protection domain.
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// The protection domain it implements.
    pub pd: PdId,
    /// The `.fi` file, for diagnostics.
    pub file: String,
    /// Imports, in source order.
    pub imports: IdVec<ImportId, Import>,
    /// Program-local structs, in source order.
    pub structs: IdVec<LocalStructId, Struct>,
    /// Memory mappings, in source order.
    pub mappings: IdVec<MappingId, Mapping>,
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
    /// The file it loaded.
    pub module: ModuleId,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A memory mapping.
#[derive(Debug, Clone, Serialize)]
pub struct Mapping {
    /// Its name.
    pub name: String,
    /// The region it maps.
    pub region: MrId,
    /// Its virtual address, written or allocated.
    pub vaddr: u64,
    /// Access permissions.
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Security label.
    pub label: SecurityLabel,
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

/// An event: `evt name(carriers) { statements }`.
#[derive(Debug, Clone, Serialize)]
pub struct EventDecl {
    /// Its name.
    pub name: String,
    /// The carriers, in order: entries of `locals`.
    pub carriers: Vec<LocalId>,
    /// Every variable of the body: carriers, then locals in source order.
    pub locals: IdVec<LocalId, Local>,
    /// The statements.
    pub body: Vec<Stmt>,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// A process: `proc Name(params) { body }`.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessDecl {
    /// Its name.
    pub name: String,
    /// The parameters, in order: entries of `locals`.
    pub params: Vec<LocalId>,
    /// Every variable of the body: parameters, `x: T;` locals and receive
    /// binders, in source order.
    pub locals: IdVec<LocalId, Local>,
    /// The process term.
    pub body: Proc,
    /// Byte span in the `.fi`.
    pub span: Range<usize>,
}

/// `@bind(platform.entry)` on a process.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within it, e.g. `notified`.
    pub entry: String,
    /// The bound process.
    pub process: ProcId,
}
