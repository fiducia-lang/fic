//! filib in a PD's link, embedded in fic ([`FILIB`]). The unit is linked
//! with filib first and the ring calls made local ([`core`]), so a driver or
//! Pancake object that calls one fails to link; `fi_dbg_*` stays global.
//!
//! A PD has no libc. C's memory routines are fic's own C ([`MEM_C`],
//! `filib/c/`), byte loops whose contracts Frama-C proves
//! (`tests/mem_proof.rs`), compiled at image build since that is when a
//! cross compiler is there. They go into the same link, ahead of filib: the
//! copies `compiler_builtins` carries are weak, so every caller — the ring,
//! the generated unit, a driver — gets the proved ones.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::c_backend::HIDDEN;

/// The memory routines' bodies and the header they include.
const MEM_C: &str = include_str!("../../filib/c/mem.c");
const MEM_H: &str = include_str!("../../filib/c/mem.h");

/// `filib` as `build.rs` built it.
const FILIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/libfilib.a"));

/// Write [`FILIB`] into `out_dir`, for linking into every PD.
pub(super) fn write_filib(out_dir: &Path) -> Result<PathBuf> {
    let lib = out_dir.join("libfilib.a");
    fs::write(&lib, FILIB).with_context(|| format!("failed to write {}", lib.display()))?;
    Ok(lib)
}

/// Write [`MEM_C`] and its header under `out_dir/runtime/`; returns the
/// source to compile.
pub(super) fn write_mem(out_dir: &Path) -> Result<PathBuf> {
    let dir = out_dir.join("runtime");
    fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let source = dir.join("mem.c");
    for (path, text) in [(&source, MEM_C), (&dir.join("mem.h"), MEM_H)] {
        fs::write(path, text).with_context(|| format!("failed to write {}", path.display()))?;
    }
    Ok(source)
}

/// `ld -r` of the unit, the memory routines `mem` and filib, then `objcopy
/// --localize-symbol` on the ring calls.
pub(super) fn core(unit: &Path, mem: &Path, filib: &Path, ld: &Path) -> Result<PathBuf> {
    let core = unit.with_extension("core.o");
    let linked = Command::new(ld)
        .arg("-r")
        .args(["-u", HIDDEN[0]])
        .arg(unit)
        .arg(mem)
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
