//! Locate and invoke the `fic` compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::config::TargetSection;

/// Resolve the path to the `fic` binary.
///
/// Resolution order:
/// 1. `$FIRE_FIC` environment variable — explicit override for CI or
///    development setups that keep `fic` outside the normal install location.
/// 2. Sysroot-relative: the directory containing the `fire` binary itself.
///    When both are installed via `cargo install`, they land in the same
///    `~/.cargo/bin/` directory.
/// 3. `"fic"` — let the OS resolve from `$PATH`. `Command::new` will produce
///    a clear "not found" error if the binary is absent.
pub fn find_fic() -> PathBuf {
    if let Ok(path) = std::env::var("FIRE_FIC") {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("fic");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from("fic")
}

/// Invoke `fic` (image generation is its default mode) and wait for it
/// to finish.
///
/// `target.sdk` / `gcc` / `ld` are set as environment variables on the child
/// process when provided; they override any values already in the environment.
/// Inherits stdout/stderr. Returns an error if `fic` exits non-zero.
pub fn invoke_fic(fic: &Path, src: &Path, out_img: &Path, target: &TargetSection) -> Result<()> {
    let mut cmd = Command::new(fic);
    cmd.args([
        src.to_str().context("src path is not valid UTF-8")?,
        &format!("--board={}", target.board),
        &format!("--build-profile={}", target.profile),
        "--output",
        out_img.to_str().context("output path is not valid UTF-8")?,
    ]);
    if target.allow_wf2_cycles {
        cmd.arg("--allow-wf2-cycles");
    }
    if let Some(v) = target.sdk.as_deref() {
        cmd.env("MICROKIT_SDK", v);
    }
    if let Some(v) = target.gcc.as_deref() {
        cmd.env("GCC", v);
    }
    if let Some(v) = target.ld.as_deref() {
        cmd.env("LD", v);
    }
    if let Some(v) = target.cake.as_deref() {
        cmd.env("CAKE_ML", v);
    }

    let status = cmd.status().with_context(|| {
        format!(
            "failed to launch fic ({}) — is it installed? \
                 Set $FIRE_FIC or run `cargo install --path fic`",
            fic.display()
        )
    })?;

    if !status.success() {
        bail!("fic exited with {status}");
    }
    Ok(())
}

/// Invoke `fic --emit=xta` and wait for it to finish.
///
/// Emits a UPPAAL XTA model to `out_xml`. When the project imports Pancake,
/// `fic` reads the contracts through `cake` (`CAKE_ML` is set from `cake`
/// when configured) and writes the preprocessed programs it verified against
/// to `build/gen/<pd>_pancake.pnk`. Inherits stdout/stderr. Returns an error
/// if `fic` exits non-zero.
pub fn invoke_fic_xta(fic: &Path, src: &Path, out_xml: &Path, cake: Option<&str>) -> Result<()> {
    let mut cmd = Command::new(fic);
    cmd.args([
        src.to_str().context("src path is not valid UTF-8")?,
        "--emit=xta",
        "--output",
        out_xml.to_str().context("output path is not valid UTF-8")?,
    ]);
    if let Some(v) = cake {
        cmd.env("CAKE_ML", v);
    }
    let status = cmd.status().with_context(|| {
        format!(
            "failed to launch fic ({}) — is it installed? \
                 Set $FIRE_FIC or run `cargo install --path fic`",
            fic.display()
        )
    })?;

    if !status.success() {
        bail!("fic exited with {status}");
    }
    Ok(())
}
