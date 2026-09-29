//! `.fi` program AST nodes: imports and memory mappings.

use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::foreign::ForeignLang;

use super::infoflow::SecurityLabel;
use super::types::{Address, Permission};

/// An import declaration referencing an external implementation file.
///
/// ## `import` Declaration (`.fi`)
///
/// Imports an external C or Rust source file and binds it to a local alias.
///
/// ```text
/// import "path/to/file.c"  as alias;
/// import "path/to/file.h"  as alias;
/// import "path/to/file.rs" as alias;
/// ```
///
/// Only `.c`, `.h`, and `.rs` extensions are accepted.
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
/// import "driver.rs" as drv;   // Rust crate root
/// import "uart.pnk"  as uart;  // Pancake translation unit
/// ```
///
/// The alias is the name a program uses at call sites (`eth.send(..)`),
/// so an import is a declaration like any other: it has a name (the
/// alias), a span, and a namespace of its own in the symbol table.
#[derive(Debug, Clone, Serialize)]
pub enum Import {
    /// Import a C file (inlined): `import "eth.c" as eth`
    CFile {
        /// Path to the C source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
        /// Byte span of the whole `import ... ;` declaration.
        span: Range<usize>,
        /// The file this import resolved to — its normalised path, the key
        /// in [`ForeignModules`](crate::foreign::ForeignModules) — recorded by
        /// the driver when it loads the file. `None` until then (the parser
        /// does no I/O), which the symbol table reads as "not loaded".
        resolved: Option<PathBuf>,
    },
    /// Import a C header (separate driver): `import "eth.h" as eth`.
    /// The generated unit includes this header; the sibling `.c` is
    /// compiled and linked alongside.
    CHeader {
        /// Path to the C header file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
        /// Byte span of the whole `import ... ;` declaration.
        span: Range<usize>,
        /// The file this import resolved to — its normalised path, the key
        /// in [`ForeignModules`](crate::foreign::ForeignModules) — recorded by
        /// the driver when it loads the file. `None` until then (the parser
        /// does no I/O), which the symbol table reads as "not loaded".
        resolved: Option<PathBuf>,
    },
    /// Import a Rust file: `import "foo.rs" as foo`
    RustFile {
        /// Path to the Rust source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
        /// Byte span of the whole `import ... ;` declaration.
        span: Range<usize>,
        /// The file this import resolved to — its normalised path, the key
        /// in [`ForeignModules`](crate::foreign::ForeignModules) — recorded by
        /// the driver when it loads the file. `None` until then (the parser
        /// does no I/O), which the symbol table reads as "not loaded".
        resolved: Option<PathBuf>,
    },
    /// Import a Pancake file: `import "uart.pnk" as uart`
    PancakeFile {
        /// Path to the Pancake source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
        /// Byte span of the whole `import ... ;` declaration.
        span: Range<usize>,
        /// The file this import resolved to — its normalised path, the key
        /// in [`ForeignModules`](crate::foreign::ForeignModules) — recorded by
        /// the driver when it loads the file. `None` until then (the parser
        /// does no I/O), which the symbol table reads as "not loaded".
        resolved: Option<PathBuf>,
    },
}

impl Import {
    /// The imported file, as written (relative to the project directory).
    pub fn path(&self) -> &Path {
        match self {
            Import::CFile { path, .. }
            | Import::CHeader { path, .. }
            | Import::RustFile { path, .. }
            | Import::PancakeFile { path, .. } => path,
        }
    }

    /// The alias call sites use: `alias.fn(..)`.
    pub fn alias(&self) -> &str {
        match self {
            Import::CFile { alias, .. }
            | Import::CHeader { alias, .. }
            | Import::RustFile { alias, .. }
            | Import::PancakeFile { alias, .. } => alias,
        }
    }

    /// The imported file's language, from the import kind.
    pub fn lang(&self) -> ForeignLang {
        match self {
            Import::CFile { .. } | Import::CHeader { .. } => ForeignLang::C,
            Import::RustFile { .. } => ForeignLang::Rust,
            Import::PancakeFile { .. } => ForeignLang::Pancake,
        }
    }

    /// Byte span of the whole `import ... ;` declaration.
    pub fn span(&self) -> &Range<usize> {
        match self {
            Import::CFile { span, .. }
            | Import::CHeader { span, .. }
            | Import::RustFile { span, .. }
            | Import::PancakeFile { span, .. } => span,
        }
    }

    /// The normalised path of the loaded file — the key it is stored under
    /// in [`ForeignModules`](crate::foreign::ForeignModules) — or `None` if the
    /// driver has not loaded it.
    pub fn resolved(&self) -> Option<&Path> {
        match self {
            Import::CFile { resolved, .. }
            | Import::CHeader { resolved, .. }
            | Import::RustFile { resolved, .. }
            | Import::PancakeFile { resolved, .. } => resolved.as_deref(),
        }
    }

    /// Record the normalised path the driver loaded this import from.
    pub fn set_resolved(&mut self, path: PathBuf) {
        match self {
            Import::CFile { resolved, .. }
            | Import::CHeader { resolved, .. }
            | Import::RustFile { resolved, .. }
            | Import::PancakeFile { resolved, .. } => *resolved = Some(path),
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
