//! `.fi` program AST nodes: imports and memory mappings.

use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::foreign::ForeignKind;

use super::infoflow::SecurityLabel;
use super::types::{Address, Permission};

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
/// The alias is the name a program uses at call sites (`eth.send(..)`),
/// so an import is a declaration like any other: it has a name (the
/// alias), a span, and an arena of its own in `rast`.
///
/// The parser records the path as written and decides nothing about the
/// file: the front end classifies it ([`kind`](Self::kind)) as it binds the
/// program, and the driver records where it was loaded from
/// ([`resolved`](Self::resolved)).
#[derive(Debug, Clone, Serialize)]
pub struct Import {
    /// The imported file, as written (relative to the project directory).
    pub path: PathBuf,
    /// The alias call sites use: `alias.fn(..)`.
    pub alias: String,
    /// Byte span of the whole `import ... ;` declaration.
    pub span: Range<usize>,
    /// What the file is, by its extension: set by the front end, `None`
    /// straight from the parser.
    pub kind: Option<ForeignKind>,
    /// The file this import resolved to — its normalised path, the key in
    /// [`ForeignModules`](crate::foreign::ForeignModules) — recorded by the
    /// driver when it loads the file. `None` until then (the parser does no
    /// I/O), which `rast` reads as "not loaded".
    pub resolved: Option<PathBuf>,
}

impl Import {
    /// The imported file, as written (relative to the project directory).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The alias call sites use: `alias.fn(..)`.
    pub fn alias(&self) -> &str {
        &self.alias
    }

    /// What the file is, once the front end has classified it.
    pub fn kind(&self) -> Option<ForeignKind> {
        self.kind
    }

    /// Byte span of the whole `import ... ;` declaration.
    pub fn span(&self) -> &Range<usize> {
        &self.span
    }

    /// The normalised path of the loaded file — the key it is stored under
    /// in [`ForeignModules`](crate::foreign::ForeignModules) — or `None` if the
    /// driver has not loaded it.
    pub fn resolved(&self) -> Option<&Path> {
        self.resolved.as_deref()
    }

    /// Record the normalised path the driver loaded this import from.
    pub fn set_resolved(&mut self, path: PathBuf) {
        self.resolved = Some(path);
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
