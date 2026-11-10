//! Locate and invoke the `fic` compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::config::TargetSection;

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

/// `-I DIR` for each of `include`.
fn includes(cmd: &mut Command, include: &[PathBuf]) {
    for dir in include {
        cmd.arg("-I").arg(dir);
    }
}

pub fn invoke_fic(
    fic: &Path,
    src: &Path,
    include: &[PathBuf],
    out_img: &Path,
    target: &TargetSection,
) -> Result<()> {
    let mut cmd = Command::new(fic);
    includes(&mut cmd, include);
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

    let status = cmd.status().with_context(|| {
        format!(
            "failed to launch fic ({}) — is it installed? \
                 Put fic beside fire or on PATH, or set $FIRE_FIC",
            fic.display()
        )
    })?;

    if !status.success() {
        bail!("fic exited with {status}");
    }
    Ok(())
}

/// `fic <src> --emit=xta [--pretty] -o <out>`: the model as text, or laid
/// out as the GUI's XML.
pub fn invoke_fic_xta(
    fic: &Path,
    src: &Path,
    include: &[PathBuf],
    out: &Path,
    pretty: bool,
) -> Result<()> {
    let mut cmd = Command::new(fic);
    includes(&mut cmd, include);
    cmd.arg(src.to_str().context("src path is not valid UTF-8")?)
        .arg("--emit=xta");
    if pretty {
        cmd.arg("--pretty");
    }
    let status = cmd
        .arg("--output")
        .arg(out.to_str().context("output path is not valid UTF-8")?)
        .status()
        .with_context(|| {
            format!(
                "failed to launch fic ({}) — is it installed? \
                 Put fic beside fire or on PATH, or set $FIRE_FIC",
                fic.display()
            )
        })?;

    if !status.success() {
        bail!("fic exited with {status}");
    }
    Ok(())
}
