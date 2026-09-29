//! QEMU runner: substitute `{img}` and spawn `qemu-system-aarch64`.

use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

pub fn run_qemu(args: &[String], img: &Path) -> Result<()> {
    let img_str = img.to_str().context("image path is not valid UTF-8")?;
    let resolved: Vec<String> = args.iter().map(|a| a.replace("{img}", img_str)).collect();

    let status = Command::new("qemu-system-aarch64")
        .args(&resolved)
        .status()
        .context("failed to launch qemu-system-aarch64 — is it installed and on PATH?")?;

    if !status.success() {
        bail!("qemu-system-aarch64 exited with {status}");
    }
    Ok(())
}
