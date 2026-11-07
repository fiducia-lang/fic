//! The platforms fic can target, and `--platform`'s selection among them.
//!
//! `@bind(<platform>.<entry>)` is a platform-neutral annotation the parser
//! records on each process; the entry points a platform expects are its own
//! module's: [`microkit`]'s `EntryPoints`.

pub mod microkit;

use anyhow::{bail, Result};

/// Platforms `fic` can currently target. `@bind(<platform>.…)` may name any
/// platform (the annotation is neutral), but only these have a backend.
pub const SUPPORTED: &[&str] = &["microkit"];

/// Validate an explicit `--platform` selection.
///
/// With no `--platform`, `fic` compiles whatever the `@bind` notation binds.
/// When one is given, it must be a platform `fic` supports.
///
/// # Errors
///
/// If `name` is not one of [`SUPPORTED`].
pub fn require_supported(name: &str) -> Result<()> {
    if SUPPORTED.contains(&name) {
        Ok(())
    } else {
        bail!(
            "unsupported --platform `{name}` (supported: {})",
            SUPPORTED.join(", ")
        )
    }
}
