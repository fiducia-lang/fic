//! Foreign declarations: the functions a program can call through an
//! `import "file" as alias;`, and the readers that produce them from
//! the imported source. No toolchain is embedded beyond what a reader
//! itself needs (libclang for C; the Pancake reader and this module's own
//! types need nothing).
//!
//! fic reads the imported source itself and records each exported function
//! as an AST node (rustc's `ast::ForeignMod`/`ForeignItemKind::Fn`, but
//! derived rather than hand-written). One [`ForeignModule`] per imported
//! file is loaded into [`ForeignModules`], beside the AST, numbered by its
//! `ModuleId`, with each program's imported files (`links`). `rast` resolves
//! an `alias.f` to the export and keeps each called function once, by
//! `FfnId`: its name and signature, lowered to fic's types
//! (`ty::foreign`, one lowering per language), in `Env.ffis`, and where it
//! is, in the store's `ffis`. The backends read the files, the called
//! functions and the links from the store.
//!
//! Signatures are kept in a **surface** form ([`ForeignType`]): the type as
//! the foreign language spells it, reduced to what any C-ABI boundary can
//! express. Lowering to fic types (`uint8_t` → a fic scalar, a pointer →
//! `Address`, `struct Slot` → a fic struct) is `ty::foreign`'s, which
//! `rast` runs on each called function, not this module's.
//!
//! Which files can be imported, what counts as exported, and how each is
//! read:
//!
//! | file      | language | reader                                                | exported functions |
//! |-----------|----------|--------------------------------------------------------|--------------------|
//! | `.h`/`.c` | C        | [`c`]: libclang, the real C front end                   | non-`static`, non-`inline` prototypes/definitions |
//! | `.pnk`    | Pancake  | [`pnk`]: a text scanner, no external tool run; its `/@ … @/` contracts parsed by the `pancake2viper` crate (linked in) and lifted in `pnk::annotation` | `export fun` (≤ 4 word arguments, one word return), with its `/@ … @/` annotations |
//!
//! Every language has a reader, so every module is complete: a call
//! resolves to one of its functions or is an error (`rast`).
//!
//! Calling convention, layout, symbol location and any runtime set-up
//! (Pancake's heap initialisation) are the backend's concern, not this
//! module's. This module keeps what the reader found — a [`ForeignContract`]
//! beside each signature; `pnk::annotation` and `c::acsl` give it meaning.

pub mod c;
pub mod calls;
pub mod contract;
pub(crate) mod export;
mod extract;
mod load;
pub mod microkit;
mod module;
pub mod pnk;

pub use export::{export, Header, DIR as INCLUDE_DIR, MARKER};
pub use extract::{extract, Lift};
pub use load::{load, parse, Reader};
pub use module::{
    Annotation, ForeignContract, ForeignFn, ForeignFnRef, ForeignKind, ForeignLang, ForeignModule,
    ForeignModules, ForeignParam, ForeignType, Link,
};
