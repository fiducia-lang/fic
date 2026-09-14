//! External tools behind a Pancake leaf: the C preprocessor and the `CakeML`
//! compiler (`cake`).
//!
//! Pancake sources are preprocessed with the C preprocessor before `cake` sees
//! them — the established Pancake practice (sDDF builds run `cat … | cpp -P`),
//! so `#include`/`#define` work and the data layer can be shared through a
//! generated `<project>_types.pnk`. Annotations survive preprocessing by
//! design (the `/@ … @/` syntax exists so cpp does not treat them as
//! comments), which also means macros *inside* contracts are expanded:
//! `r < ROUNDS` reaches `cake` as `r < 5`.
//!
//! `cake` is located through `$CAKE_ML` (the variable pancake2viper uses too)
//! or `cake` on `PATH`. It reads the program on stdin; the explorer listing
//! and the generated assembly come back on stdout, errors on stderr with a
//! non-zero exit.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

/// Environment variable naming the `cake` binary (shared with pancake2viper).
pub const CAKE_ENV: &str = "CAKE_ML";

/// Suffix of the preprocessed per-PD Pancake program written to the generated
/// sources directory: `<pd>_pancake.pnk`. `fire verify` feeds these files to
/// pancake2viper.
pub const PREPROCESSED_SUFFIX: &str = "_pancake.pnk";

/// Suffix of the raw per-PD concatenation of `.pnk` imports (cpp input).
const CONCAT_SUFFIX: &str = ".cat.pnk";

/// Locate the `CakeML` compiler: `$CAKE_ML`, else `cake` on `PATH`.
pub fn find_cake() -> Result<PathBuf> {
    if let Ok(path) = std::env::var(CAKE_ENV) {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
        bail!(
            "{CAKE_ENV} points at {} which is not a file",
            path.display()
        );
    }
    which::which("cake").with_context(|| {
        format!(
            "CakeML compiler not found — set {CAKE_ENV} to the `cake` binary or add it to PATH \
             (Pancake imports need it for --emit=xta and image generation)"
        )
    })
}

/// Path of the preprocessed Pancake program for `pd` inside `gen_dir`.
pub fn preprocessed_path(gen_dir: &Path, pd: &str) -> PathBuf {
    gen_dir.join(format!("{pd}{PREPROCESSED_SUFFIX}"))
}

/// Remove every preprocessed program and concatenation left in `gen_dir` by
/// an earlier run, so a PD that dropped its Pancake import does not leave a
/// stale file for `fire verify` to pick up.
pub fn clear_stale(gen_dir: &Path) -> Result<()> {
    let Ok(entries) = fs::read_dir(gen_dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(PREPROCESSED_SUFFIX) || name.ends_with(CONCAT_SUFFIX) {
            fs::remove_file(&path)
                .with_context(|| format!("failed to remove stale {}", path.display()))?;
        }
    }
    Ok(())
}

/// Concatenate a PD's `.pnk` imports (in import order) and run the C
/// preprocessor over them. Writes `<gen_dir>/<pd>.cat.pnk` and
/// `<gen_dir>/<pd>_pancake.pnk`; returns the latter.
///
/// Uses `$GCC -E` when the cross-compiler is configured (the same binary that
/// assembles the Pancake output), otherwise the host `cc -E`. `-nostdinc`
/// keeps system headers out; `include_dirs` (the project directory and the
/// generated sources directory) resolve `#include "…"`.
pub fn preprocess(
    pd: &str,
    pnk_files: &[PathBuf],
    include_dirs: &[&Path],
    gen_dir: &Path,
) -> Result<PathBuf> {
    fs::create_dir_all(gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;

    let concat = gen_dir.join(format!("{pd}{CONCAT_SUFFIX}"));
    let mut text = String::new();
    for file in pnk_files {
        let source = fs::read_to_string(file)
            .with_context(|| format!("failed to read Pancake import {}", file.display()))?;
        text.push_str(&source);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    fs::write(&concat, &text).with_context(|| format!("failed to write {}", concat.display()))?;

    let (cpp, label) = match std::env::var("GCC") {
        Ok(gcc) => (PathBuf::from(gcc), "$GCC"),
        Err(_) => (PathBuf::from("cc"), "cc"),
    };
    let mut cmd = Command::new(&cpp);
    cmd.args(["-E", "-P", "-x", "c", "-nostdinc"]);
    for dir in include_dirs {
        cmd.arg(format!("-I{}", dir.display()));
    }
    cmd.arg(&concat);
    let output = cmd.output().with_context(|| {
        format!(
            "failed to run the C preprocessor ({label} = {})",
            cpp.display()
        )
    })?;
    if !output.status.success() {
        bail!(
            "preprocessing {} failed ({label} -E -P):\n{}",
            concat.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let out = preprocessed_path(gen_dir, pd);
    fs::write(&out, &output.stdout)
        .with_context(|| format!("failed to write {}", out.display()))?;
    Ok(out)
}

/// Run `cake` with `args`, feeding `input` on stdin. Returns stdout; a
/// non-zero exit surfaces stderr (cake reports `### ERROR: …` there).
/// Warnings on stderr with a zero exit are forwarded to our stderr.
fn run_cake(cake: &Path, args: &[&str], input: &Path) -> Result<String> {
    let stdin =
        fs::File::open(input).with_context(|| format!("failed to open {}", input.display()))?;
    let output = Command::new(cake)
        .args(args)
        .stdin(Stdio::from(stdin))
        .output()
        .with_context(|| format!("failed to run {} {}", cake.display(), args.join(" ")))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!(
            "cake {} failed on {} ({}):\n{}",
            args.join(" "),
            input.display(),
            output.status,
            stderr.trim_end()
        );
    }
    if !stderr.trim().is_empty() {
        eprintln!("{}", stderr.trim_end());
    }
    String::from_utf8(output.stdout).context("cake output is not UTF-8")
}

/// The explorer listing (`cake --pancake --explore`) of a preprocessed program.
pub fn explore(cake: &Path, preprocessed: &Path) -> Result<String> {
    run_cake(cake, &["--pancake", "--explore"], preprocessed)
}

/// Compile a preprocessed program to assembly for `target`
/// (`cake --pancake --target=<target> --main_return=true`), writing `out_s`.
///
/// `--main_return=true` makes `cml_main` return to the C caller once the
/// Pancake `main` has run, which is what lets generated C call the program's
/// `export fun`s afterwards.
pub fn compile_to_asm(cake: &Path, preprocessed: &Path, target: &str, out_s: &Path) -> Result<()> {
    let target_flag = format!("--target={target}");
    let asm = run_cake(
        cake,
        &["--pancake", &target_flag, "--main_return=true"],
        preprocessed,
    )?;
    fs::write(out_s, asm).with_context(|| format!("failed to write {}", out_s.display()))
}

/// Map a Microkit board to a `cake --target` value.
///
/// Only boards the C backend knows how to compile for are accepted (see
/// `compile::board_cpu`); RISC-V boards map to `riscv`.
pub fn pancake_target(board: &str) -> Result<&'static str> {
    match board {
        "qemu_virt_aarch64" | "kria_k26" => Ok("arm8"),
        b if b.contains("riscv") => Ok("riscv"),
        _ => bail!(
            "no Pancake target known for board `{board}` \
             (qemu_virt_aarch64 and kria_k26 → arm8; *riscv* boards → riscv)"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_to_cake_target() {
        assert_eq!(pancake_target("qemu_virt_aarch64").unwrap(), "arm8");
        assert_eq!(pancake_target("kria_k26").unwrap(), "arm8");
        assert_eq!(pancake_target("qemu_virt_riscv64").unwrap(), "riscv");
        assert!(pancake_target("x86_64_generic").is_err());
    }

    #[test]
    fn stale_outputs_are_removed() {
        let dir = std::env::temp_dir().join(format!("fic-pancake-stale-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let stale = preprocessed_path(&dir, "old_pd");
        let concat = dir.join("old_pd.cat.pnk");
        let keep = dir.join("keep.c");
        fs::write(&stale, "").unwrap();
        fs::write(&concat, "").unwrap();
        fs::write(&keep, "").unwrap();

        clear_stale(&dir).unwrap();

        assert!(!stale.exists());
        assert!(!concat.exists());
        assert!(keep.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_dir_is_not_an_error() {
        assert!(clear_stale(Path::new("/nonexistent/fic-pancake")).is_ok());
    }
}
