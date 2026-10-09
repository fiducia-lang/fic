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

use crate::ast::{Fiducia, Import, Program};

/// The `.pnk` imports of a program, in import order: `(alias, path)`.
pub fn pancake_imports(program: &Program) -> Vec<(&str, &std::path::Path)> {
    program
        .imports
        .iter()
        .filter_map(|i| match i {
            Import::PancakeFile { path, alias, .. } => Some((alias.as_str(), path.as_path())),
            _ => None,
        })
        .collect()
}

/// `true` when some PD imports a `.pnk` file.
pub fn has_pancake_imports(fiducia: &Fiducia) -> bool {
    fiducia
        .programs
        .iter()
        .any(|p| !pancake_imports(&p.program).is_empty())
}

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
