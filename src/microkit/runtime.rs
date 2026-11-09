//! filib, fic's PD runtime, in a PD's link. `build.rs` builds it with fic
//! for `aarch64-unknown-none` and fic embeds it ([`FILIB`]), so an installed
//! `fic` needs no Rust compiler.
//!
//! Foreign code reaches a channel only through `!` and `?`, never through
//! filib's ring calls. So a PD's generated unit is linked with filib first,
//! on its own, and the ring calls are made local to that object ([`core`]);
//! only then are the drivers and the Pancake linked in, where a ring call is
//! an undefined reference. `fi_dbg_*` stays global, for foreign code to
//! print through. A `.c` import shares the unit's translation unit, so there
//! the unit declares the ring calls only after its imports
//! (`c_backend/ring.rs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::c_backend::RING_CALLS;

/// `filib` as `build.rs` built it.
const FILIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libfilib.a"));

/// Write [`FILIB`] into `out_dir`, for linking into every PD.
pub(super) fn write_filib(out_dir: &Path) -> Result<PathBuf> {
    let lib = out_dir.join("libfilib.a");
    fs::write(&lib, FILIB).with_context(|| format!("failed to write {}", lib.display()))?;
    Ok(lib)
}

/// The unit's object linked with `filib` into one object beside it, the
/// ring calls local to it: `ld -r`, pulling filib's calls in whether or not
/// the unit calls them, then `objcopy --localize-symbol`.
pub(super) fn core(unit: &Path, filib: &Path, ld: &Path) -> Result<PathBuf> {
    let core = unit.with_extension("core.o");
    let linked = Command::new(ld)
        .arg("-r")
        .args(["-u", RING_CALLS[0]])
        .arg(unit)
        .arg(filib)
        .arg("-o")
        .arg(&core)
        .status()
        .with_context(|| format!("failed to run {}", ld.display()))?;
    if !linked.success() {
        bail!("failed to link {} with filib", unit.display());
    }
    let objcopy = sibling(ld, "objcopy")?;
    let mut localize = Command::new(&objcopy);
    for call in RING_CALLS {
        localize.arg(format!("--localize-symbol={call}"));
    }
    let localized = localize
        .arg(&core)
        .status()
        .with_context(|| format!("failed to run {}", objcopy.display()))?;
    if !localized.success() {
        bail!("failed to hide filib's ring calls in {}", core.display());
    }
    Ok(core)
}

/// The tool `name` of the toolchain `$LD` is from: `aarch64-none-elf-ld`
/// gives `aarch64-none-elf-<name>` beside it.
fn sibling(ld: &Path, name: &str) -> Result<PathBuf> {
    let prefix = ld
        .file_name()
        .and_then(|f| f.to_str())
        .and_then(|f| f.strip_suffix("ld"))
        .with_context(|| format!("$LD {} is not a linker named `…ld`", ld.display()))?;
    Ok(ld.with_file_name(format!("{prefix}{name}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objcopy_is_the_linker_s_sibling() {
        let ld = Path::new("/opt/arm/bin/aarch64-none-elf-ld");
        assert_eq!(
            sibling(ld, "objcopy").unwrap(),
            Path::new("/opt/arm/bin/aarch64-none-elf-objcopy")
        );
        assert!(sibling(Path::new("/usr/bin/lld-link"), "objcopy").is_err());
    }
}
