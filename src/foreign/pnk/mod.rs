//! Pancake: the reader (`pnk.rs`, a scanner running no external tool) and the lifting
//! of its `/@ … @/` annotations through the `pancake2viper` crate
//! (`annotation.rs`). `pancake2viper` proves the contracts against the code;
//! the model assumes them (see `demo/pingpongpan/README.md`).
//!
//! Contract extraction is easy for Pancake specifically: an exported
//! function takes and returns only words and can't see the generated C's
//! state, so its whole effect on the model is its return value — exactly
//! the `ensures` on `retval`.

pub mod annotation;
mod header;
// The reader, named for the language.
#[allow(clippy::module_inception)]
mod pnk;

pub(crate) use pnk::Pancake;

use crate::ast::{Fiducia, Program};
use crate::foreign::ForeignKind;

/// The `.pnk` imports of a program, in import order: `(alias, path)`.
pub fn pancake_imports(program: &Program) -> Vec<(&str, &std::path::Path)> {
    program
        .imports
        .iter()
        .filter(|i| ForeignKind::of(&i.path) == Some(ForeignKind::Pancake))
        .map(|i| (i.alias.as_str(), i.path.as_path()))
        .collect()
}

/// `true` when some PD imports a `.pnk` file.
pub fn has_pancake_imports(fiducia: &Fiducia) -> bool {
    fiducia
        .programs
        .iter()
        .any(|p| !pancake_imports(p).is_empty())
}

/// The most parameters `CakeML` lets an exported function take from C.
pub const MAX_EXPORT_ARGS: usize = 4;

/// Microkit entry points the generated C defines: a Pancake export of the
/// same name would be a second global definition in the PD's ELF.
pub const ENTRY_POINTS: [&str; 3] = ["init", "notified", "protected"];

/// The Microkit calls `filib` provides to Pancake. `@name(0, 0, 0, x)` calls the
/// C symbol `ffi<name>`, which is also the verifier method pancake2viper
/// expects. Channel operations are absent on purpose: an event performed from
/// Pancake is invisible to the model.
pub const MICROKIT_FFI: [&str; 4] = [
    "microkit_dbg_putc",
    "microkit_dbg_put8",
    "microkit_dbg_put32",
    "microkit_dbg_puts",
];
