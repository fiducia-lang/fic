//! `.fi` program AST nodes: the [`Program`], its imports, memory mappings
//! and entry-point bindings.

use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use super::event::EvtDecl;
use super::infoflow::SecurityLabel;
use super::process::ProcessDecl;
use super::statement::VarDecl;
use super::types::{Address, Permission};

/// A parsed `.fi` program — a protection domain implementation.
///
/// Contains imports (external C/Pancake files), memory mappings, and variable declarations.
///
/// ```
/// let prog = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
/// assert_eq!(prog.imports.len(), 1);
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct Program {
    /// External file imports.
    pub imports: Vec<Import>,
    /// Memory mapping declarations.
    pub mappings: Vec<MappingDecl>,
    /// Local variable declarations: the program's, its PD's state.
    pub vars: Vec<VarDecl>,
    /// Computation event declarations from one or more `Events:` sections.
    pub events: Vec<EvtDecl>,
    /// Sub-process declarations from one or more `Process:` sections.
    pub processes: Vec<ProcessDecl>,
    /// Platform entry-point bindings, resolved to the owning process as each
    /// `@bind`-annotated process is parsed; a `(platform, entry)` is bound by
    /// at most one process, the parser rejecting the second.
    pub entry_bindings: Vec<EntryBinding>,
}

/// One resolved platform entry-point binding: `@bind(<platform>.<entry>)` on
/// the process at [`Self::process`] (an index into [`Program::processes`]).
#[derive(Debug, Clone, Serialize)]
pub struct EntryBinding {
    /// Platform namespace, e.g. `microkit`.
    pub platform: String,
    /// Entry point within the platform, e.g. `init` / `notified`.
    pub entry: String,
    /// Index into [`Program::processes`] of the bound process.
    pub process: usize,
}

/// An import, `import "path" as alias;`: a C (`.c`, `.h`) or Pancake
/// (`.pnk`) file whose functions the program calls as `alias.f(..)`.
///
/// The language reference has the forms and rules:
/// [Imports](https://fiducia-lang.github.io/docs/lang-spec/items/imports-and-mappings.html#imports) and
/// [Foreign Functions](https://fiducia-lang.github.io/docs/lang-spec/ffi/foreign-functions.html).
///
/// The parser records the path as written and decides nothing about the
/// file: what it is follows from its extension
/// ([`ForeignKind::of`](crate::foreign::ForeignKind::of)), which the front
/// end checks as it binds the program, and the file it names is the
/// loaded-modules store's to say
/// ([`ForeignModules::module`](crate::foreign::ForeignModules::module)).
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    /// The imported file, as written (relative to the project directory).
    pub path: PathBuf,
    /// The alias call sites use: `alias.fn(..)`.
    pub alias: String,
    /// Byte span of the whole `import ... ;` declaration.
    pub span: Range<usize>,
}

/// A mapping of a memory region into this PD,
/// `[High|Low] Mapping name(region [, vaddr], "perms" [, cached]);`.
///
/// The language reference has its fields and rules:
/// [Mappings](https://fiducia-lang.github.io/docs/lang-spec/items/imports-and-mappings.html#mappings).
#[derive(Debug, Clone, Serialize)]
pub struct MappingDecl {
    /// Information flow security label (defaults to `Low`).
    pub security_label: SecurityLabel,
    /// Mapping name.
    pub name: String,
    /// Name of the memory region to map.
    pub mem_region: String,
    /// Optional fixed virtual address.
    pub vaddr: Option<Address>,
    /// Access permissions (r, rw, rx, rwx, etc.).
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Byte offset of `mem_region` identifier in the source.
    pub mem_region_offset: usize,
    /// Byte offset of the vaddr value (or closing paren if absent).
    pub vaddr_offset: usize,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl Display for MappingDecl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "region: {}, security: {}, perms: {}, cached: {}",
            self.mem_region, self.security_label, self.perms, self.cached
        )
    }
}
