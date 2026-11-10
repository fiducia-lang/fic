//! filib in a PD's link, embedded in fic ([`FILIB`]). The unit is linked
//! with filib first and the ring calls made local ([`core`]), so a driver or
//! Pancake object that calls one fails to link; `fi_dbg_*` stays global, and
//! so do C's memory routines ([`LIBC`]), which a PD has no libc for.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::c_backend::HIDDEN;

/// What a PD's C may call of libc: compiler-builtins' routines in filib.
pub const LIBC: [&str; 5] = ["memcpy", "memmove", "memset", "memcmp", "bcmp"];

/// `filib` as `build.rs` built it.
const FILIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libfilib.a"));

/// Write [`FILIB`] into `out_dir`, for linking into every PD.
pub(super) fn write_filib(out_dir: &Path) -> Result<PathBuf> {
    let lib = out_dir.join("libfilib.a");
    fs::write(&lib, FILIB).with_context(|| format!("failed to write {}", lib.display()))?;
    Ok(lib)
}

/// `ld -r` of the unit and filib, keeping [`LIBC`], then `objcopy
/// --localize-symbol` on the ring calls.
pub(super) fn core(unit: &Path, filib: &Path, ld: &Path) -> Result<PathBuf> {
    let core = unit.with_extension("core.o");
    let linked = Command::new(ld)
        .arg("-r")
        .args(["-u", HIDDEN[0]])
        .args(LIBC.iter().flat_map(|f| ["-u", f]))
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
    for call in HIDDEN {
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

/// `aarch64-none-elf-<name>` beside `$LD`.
pub(super) fn sibling(ld: &Path, name: &str) -> Result<PathBuf> {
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
