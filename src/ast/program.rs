//! `.fi` program AST nodes: imports and memory mappings.

use std::fmt::{self, Display, Formatter};
use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;

use super::infoflow::SecurityLabel;
use super::types::{Address, Permission};

/// An import declaration referencing an external implementation file.
///
/// ## `import` Declaration (`.fi`)
///
/// Imports an external C, Rust, or Pancake source file and binds it to a
/// local alias.
///
/// ```text
/// import "path/to/file.c"   as alias;
/// import "path/to/file.h"   as alias;
/// import "path/to/file.rs"  as alias;
/// import "path/to/file.pnk" as alias;
/// ```
///
/// Only `.c`, `.h`, `.rs`, and `.pnk` extensions are accepted.
/// The alias is used to call functions from the imported file at runtime.
///
/// A `.h` import is the *separate-driver* form: the generated translation
/// unit `#include`s the header (declarations only) and the paired sibling
/// `.c` (e.g. `eth.h` → `eth.c`) is compiled and linked alongside it. A
/// `.c` import is the legacy *inlined* form: the driver source is textually
/// `#include`d into the generated unit (single translation unit).
///
/// A `.pnk` import is a *Pancake leaf*: the file's `export fun`s are
/// compiled by the verified CakeML/Pancake compiler, linked into the PD, and
/// called from the generated C. Their Viper contracts (`/@ ensures … @/`)
/// double as the UPPAAL model's summary of each call (see `crate::pancake`).
///
/// ```text
/// import "eth.h"        as eth;   // separate driver: include eth.h, link eth.c
/// import "eth.c"        as eth;   // inlined driver: #include <eth.c>
/// import "driver.rs"    as drv;
/// import "pingpong.pnk" as io;    // Pancake leaf with Viper contracts
/// ```
#[derive(Debug, Clone, Serialize)]
pub enum Import {
    /// Import a C file (inlined): `import "eth.c" as eth`
    CFile {
        /// Path to the C source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
    /// Import a C header (separate driver): `import "eth.h" as eth`.
    /// The generated unit includes this header; the sibling `.c` is
    /// compiled and linked alongside.
    CHeader {
        /// Path to the C header file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
    /// Import a Rust file: `import "foo.rs" as foo`
    RustFile {
        /// Path to the Rust source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
    /// Import a Pancake file (leaf functions with Viper contracts):
    /// `import "pingpong.pnk" as io`. Compiled with `cake --pancake` and
    /// linked into the PD; its `export fun`s are called from generated C.
    PancakeFile {
        /// Path to the Pancake source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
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
