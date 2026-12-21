//! `.fi` program AST nodes: the [`Program`], its imports, memory mappings
//! and entry-point bindings.

use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use crate::ast;
use crate::typ::scope::Scope;
use crate::typ::typ::Address;

use super::event::EvtDecl;
use super::infoflow::SecurityLabel;
use super::process::ProcessDecl;
use super::statement::VarDecl;

/// A parsed `.fi` program — a protection domain implementation.
///
/// Contains imports (external C/Pancake files), memory mappings, and variable declarations.
///
/// ```
/// let prog = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
/// assert_eq!(prog.imports.len(), 1);
/// ```
#[derive(Debug, Clone)]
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

impl From<ast::Program> for Program {
    fn from(value: ast::Program) -> Self {
        Program {
            imports: value.imports.iter().map(|i| i.clone().into()).collect(),
            mappings: value.mappings.iter().map(|m| m.clone().into()).collect(),
            vars: value.vars.iter().map(|v| v.clone().into()).collect(),
            events: value.events.iter().map(|e| e.clone().into()).collect(),
            processes: value.processes.iter().map(|p| p.clone().into()).collect(),
            entry_bindings: value
                .entry_bindings
                .iter()
                .map(|e| e.clone().into())
                .collect(),
        }
    }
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

impl From<ast::EntryBinding> for EntryBinding {
    fn from(value: ast::EntryBinding) -> Self {
        Self {
            platform: value.platform,
            entry: value.entry,
            process: value.process,
        }
    }
}

/// An import declaration referencing an external implementation file.
///
/// ## `import` Declaration (`.fi`)
///
/// Imports an external C or Pancake source file and binds it to a local
/// alias.
///
/// ```text
/// import "path/to/file.c"   as alias;
/// import "path/to/file.h"   as alias;
/// import "path/to/file.pnk" as alias;
/// ```
///
/// Only `.c`, `.h`, and `.pnk` extensions are accepted: the languages fic
/// has a reader for, so every call resolves to a function it has read.
/// The alias is used to call functions from the imported file at runtime.
///
/// A `.h` import is the *separate-driver* form: the generated translation
/// unit `#include`s the header (declarations only) and the paired sibling
/// `.c` (e.g. `eth.h` → `eth.c`) is compiled and linked alongside it. A
/// `.c` import is the legacy *inlined* form: the driver source is textually
/// `#include`d into the generated unit (single translation unit).
///
/// ```text
/// import "eth.h"     as eth;   // separate driver: include eth.h, link eth.c
/// import "eth.c"     as eth;   // inlined driver: #include <eth.c>
/// import "uart.pnk"  as uart;  // Pancake translation unit
/// ```
///
/// The alias is the name a program uses at call sites (`eth.send(..)`):
/// it names the file only while the program's calls are resolved.
///
/// Language reference: [Imports](https://fiducia-lang.github.io/docs/lang-spec/items/imports-and-mappings.html#imports),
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

impl From<ast::Import> for Import {
    fn from(value: ast::Import) -> Self {
        Self {
            path: value.path,
            alias: value.alias,
            span: value.span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Read-only.
    R,
    /// Read-write.
    RW,
    /// Read-execute.
    RX,
    /// Read-write-execute.
    RWX,
    /// Execute-only.
    X,
    /// Write-execute.
    WX,
}

impl From<ast::Permission> for Permission {
    fn from(value: ast::Permission) -> Self {
        match value {
            ast::Permission::R => Permission::R,
            ast::Permission::RW => Permission::RW,
            ast::Permission::RX => Permission::RX,
            ast::Permission::RWX => Permission::RWX,
            ast::Permission::X => Permission::X,
            ast::Permission::WX => Permission::WX,
        }
    }
}

impl From<Permission> for u8 {
    fn from(value: Permission) -> Self {
        match value {
            Permission::R => 0b100,
            Permission::RW => 0b110,
            Permission::RX => 0b101,
            Permission::RWX => 0b111,
            Permission::X => 0b001,
            Permission::WX => 0b011,
        }
    }
}

/// Memory mapping declaration.
///
/// ## `Mapping` Declaration (`.fi`)
///
/// Maps a declared memory region into this protection domain's virtual address space.
///
/// ```text
/// [High|Low] Mapping name(memRegion [, vaddr], "perms" [, cached]);
/// ```
///
/// | Parameter   | Type    | Required | Default | Description |
/// |-------------|---------|----------|---------|-------------|
/// | `memRegion` | ident   | yes      | —       | Name of a `MemoryRegion` declared in the `.fis` file |
/// | `vaddr`     | hex     | no       | auto    | Virtual address; auto-allocated if omitted |
/// | `"perms"`   | string  | yes      | —       | Permission string: `"r"`, `"rw"`, `"rx"`, `"rwx"`, `"x"`, `"wx"` |
/// | `cached`    | bool    | no       | true    | Whether the mapping uses the CPU cache |
///
/// The security label must be ≥ the mapped region's label (no `High`→`Low` downgrade).
///
/// ```text
/// Mapping ring_buf(ring_buffer_outer, 0x3_000_000, "rw");         // fixed vaddr
/// Mapping pkt_buf(packet_buffer_outer, "rw", true);               // auto vaddr, cached
/// High Mapping secret(high_region, "r");                          // High mapping
/// Low  Mapping io(mmio_region, 0x2_000_000, "rw", false);        // uncached MMIO
/// ```
///
/// Language reference: [Mappings](https://fiducia-lang.github.io/docs/lang-spec/items/imports-and-mappings.html#mappings).
#[derive(Debug, Clone)]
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

impl From<ast::MappingDecl> for MappingDecl {
    fn from(value: ast::MappingDecl) -> Self {
        MappingDecl {
            security_label: value.security_label.into(),
            name: value.name,
            mem_region: value.mem_region,
            vaddr: value.vaddr.map(|a| a.into()),
            perms: value.perms.into(),
            cached: value.cached,
            mem_region_offset: value.mem_region_offset,
            vaddr_offset: value.vaddr_offset,
            span: value.span,
        }
    }
}
