//! QEMU runner: substitute `{img}` and spawn `qemu-system-aarch64`.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

/// Spawn `qemu-system-aarch64` with the arguments from `project.toml`.
///
/// Every occurrence of the literal string `{img}` in any argument is replaced
/// with the absolute path to the built Microkit image before the process is
/// launched.
///
/// Inherits stdin/stdout/stderr so QEMU's serial output streams directly to
/// the terminal.
pub fn run_qemu(args: &[String], img: &Path) -> Result<()> {
    let img_str = img.to_str().context("image path is not valid UTF-8")?;
    let resolved: Vec<String> = args
        .iter()
        .map(|a| a.replace("{img}", img_str))
        .collect();

    let status = Command::new("qemu-system-aarch64")
        .args(&resolved)
        .status()
        .context(
            "failed to launch qemu-system-aarch64 — is it installed and on PATH?",
        )?;

    if !status.success() {
        bail!("qemu-system-aarch64 exited with {status}");
    }
    Ok(())
}
