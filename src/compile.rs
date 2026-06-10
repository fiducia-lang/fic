//! C file compilation and Microkit image generation.

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use microkit_tool::{build::build, sdf::SystemDescription, sel4::Config};

use crate::codegen::prune_missing_setvars;

/// Compile a C source file and link it into a bare-metal ELF for the given Microkit board.
///
/// Invokes the `AArch64` cross-compiler (`$GCC`) and linker (`$LD`) against the
/// Microkit SDK headers and linker script for the specified board/profile pair.
///
/// # Pipeline
///
/// 1. Compile `file` → `<parent>/build/<stem>.o` using `-mcpu`, `-nostdlib`,
///    `-ffreestanding`, and the SDK include path for the board.
/// 2. Link the object against `libmicrokit` using `microkit.ld` →
///    `<parent>/build/<stem>.elf`.
///
/// # Environment variables
///
/// | Variable | Description |
/// |----------|-------------|
/// | `GCC` | Full path to the `AArch64` cross-compiler binary |
/// | `LD` | Full path to the `AArch64` cross-linker binary |
/// | `MICROKIT_SDK` | Path to the extracted Microkit SDK |
///
/// # Errors
///
/// Returns an error if any environment variable is missing, the SDK board path
/// does not exist, the compiler exits non-zero, or the linker exits non-zero.
#[allow(clippy::too_many_lines)]
pub fn compile_c_file(file: &Path, board: &String, config: &String) -> Result<()> {
    let cc_env = std::env::var("GCC");
    let ld_env = std::env::var("LD");

    let cc_dir = match cc_env {
        Ok(ref value) => Path::new(value),
        Err(err) => bail!("Could not read GCC environment variable: {err}"),
    };

    let ld_dir = match ld_env {
        Ok(ref value) => Path::new(value),
        Err(err) => bail!("Could not read LD environment variable: {err}"),
    };

    let cpu = match board.as_str() {
        "qemu_virt_aarch64" | "kria_k26" => "cortex-a53",
        _ => "",
    };

    let sdk_env = std::env::var("MICROKIT_SDK");
    let sdk_dir = match sdk_env {
        Ok(ref value) => Path::new(value),
        Err(err) => bail!("Could not read MICROKIT_SDK environment variable: {err}"),
    };

    let boards_path = sdk_dir.join("board");
    if !boards_path.exists() || !boards_path.is_dir() {
        bail!(
            "SDK directory '{}' does not have a 'board' sub-directory.",
            sdk_dir.display()
        );
    }

    let board_path = boards_path.join(board).join(config);
    if !board_path.exists() {
        bail!("board path '{}' does not exist.", board_path.display());
    }

    let compiled = std::process::Command::new(cc_dir)
        .arg(format!("-mcpu={cpu}"))
        .arg("-mstrict-align")
        .arg("-nostdlib")
        .arg("-ffreestanding")
        .arg("-g")
        .arg("-Wall")
        .arg("-Wno-array-bounds")
        .arg("-Wno-unused-variable")
        .arg("-Wno-unused-function")
        .arg("-Werror")
        .arg(format!("-I{}/include", board_path.display()))
        .arg(format!("-DBOARD_{board}"))
        .arg(format!("{}", file.display()))
        .arg("-c")
        .args([
            "-o",
            format!(
                "{}/build/{}.o",
                file.parent().unwrap().display(),
                file.file_stem().unwrap().display()
            )
            .as_str(),
        ])
        .spawn()
        .map_err(anyhow::Error::new)?
        .wait()
        .map_err(anyhow::Error::new)?;

    if !compiled.success() {
        bail!("failed to compile {}", file.display());
    }

    let linked = std::process::Command::new(ld_dir)
        .arg(format!("-L{}/lib", board_path.display()))
        .arg(
            format!(
                "{}/build/{}.o",
                file.parent().unwrap().display(),
                file.file_stem().unwrap().display()
            )
            .as_str(),
        )
        .arg("-lmicrokit")
        .arg("-Tmicrokit.ld")
        .args([
            "-o",
            format!(
                "{}/build/{}.elf",
                file.parent().unwrap().display(),
                file.file_stem().unwrap().display()
            )
            .as_str(),
        ])
        .spawn()
        .map_err(anyhow::Error::new)?
        .wait()
        .map_err(anyhow::Error::new)?;

    if !linked.success() {
        bail!("failed to link {}", file.display());
    }

    Ok(())
}

/// Generate a bootable Microkit image from a system description and pre-built ELFs.
///
/// Delegates to [`microkit_tool::build`], which packs the loader, seL4 kernel,
/// and all protection domain ELFs (located via `search_paths`) into a single
/// bootable image file at `output`. A build report is written to `report`.
///
/// # Environment variables
///
/// | Variable | Description |
/// |----------|-------------|
/// | `MICROKIT_SDK` | Path to the extracted Microkit SDK |
///
/// # Errors
///
/// Returns an error if `MICROKIT_SDK` is not set or if the underlying
/// `microkit_tool::build` call fails (e.g. missing ELF, loader overflow).
pub fn generate_image(
    kernel_config: &Config,
    board: &String,
    config: &String,
    system: &mut SystemDescription,
    search_paths: Vec<PathBuf>,
    output: &String,
    report: &String,
) -> Result<()> {
    let sdk_env = std::env::var("MICROKIT_SDK");
    let sdk_dir = match sdk_env {
        Ok(ref value) => Path::new(value),
        Err(err) => bail!("Could not read MICROKIT_SDK environment variable: {err}"),
    };
    // Auto-emitted mapping setvars are candidates; keep only those whose
    // symbol exists in the compiled ELF (the loader errors on missing symbols).
    prune_missing_setvars(system, &search_paths).map_err(anyhow::Error::msg)?;
    build(
        kernel_config,
        board,
        config,
        system,
        sdk_dir,
        search_paths,
        output,
        report,
        None,
        None,
    )
    .map_err(anyhow::Error::msg)
}
