//! C and Pancake compilation and Microkit image generation.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use microkit_tool::argparse::Args;
use microkit_tool::sdk::Sdk;
use microkit_tool::{build::build_system, sdf::SystemDescription, sel4::Config};

use crate::ast::{Fiducia, Import};
use crate::pancake::toolchain;
//use crate::codegen::prune_missing_setvars;

/// Top-level directory names conventionally used to hold public headers,
/// paired with a sibling `src/` directory holding the matching `.c`.
const HEADER_DIR_NAMES: &[&str] = &["include", "header", "headers", "c", "inc"];

/// Suffix pairing a Pancake import with its optional C FFI shim:
/// `pingpong.pnk` → `pingpong_ffi.c` (the `ffi<name>` functions its `@name`
/// calls need, in the sDDF C-wrapper style).
const PANCAKE_FFI_SUFFIX: &str = "_ffi.c";

/// Resolve a `.h` import path to its paired `.c` source path.
///
/// Tries, in order, and takes the first candidate that exists on disk
/// under `input`:
/// - Flat: the `.c` is a sibling of the `.h` (`eth.h` → `eth.c`).
/// - `header/` subfolder: a `.h` living in a directory named `header` pairs
///   with the `.c` in that directory's parent (`c/header/eth.h` → `c/eth.c`).
/// - Nested `src/`: a `.h`'s own directory has a `src/` subdirectory holding
///   the `.c` (`c/eth.h` → `c/src/eth.c`) — headers and sources share one
///   top-level folder, split by a nested `src/`.
/// - `<headerdir>/` + `src/` split: a `.h` whose *top-level* directory is a
///   conventional header-dir name pairs with the `.c` in a sibling `src/`
///   at the project root (`include/eth.h` → `src/eth.c`) — the
///   common-C-practice split of interface from implementation.
///
/// Falls back to the flat sibling if none of the above exist, so a genuine
/// missing-file error still names the path the user actually wrote.
fn source_for_header(input: &Path, header_path: &Path) -> PathBuf {
    let sibling = header_path.with_extension("c");
    if input.join(&sibling).exists() {
        return sibling;
    }

    if let Some(parent) = header_path.parent() {
        if parent.file_name() == Some(std::ffi::OsStr::new("header")) {
            let sibling_dir = parent.parent().unwrap_or_else(|| Path::new(""));
            let stem = header_path.file_stem().unwrap_or_default();
            let candidate = sibling_dir.join(stem).with_extension("c");
            if input.join(&candidate).exists() {
                return candidate;
            }
        }

        let stem = header_path.file_stem().unwrap_or_default();
        let nested = parent.join("src").join(stem).with_extension("c");
        if input.join(&nested).exists() {
            return nested;
        }
    }

    let mut components: Vec<_> = header_path.components().collect();
    if let Some(std::path::Component::Normal(top)) = components.first() {
        if HEADER_DIR_NAMES.contains(&top.to_string_lossy().as_ref()) {
            components[0] = std::path::Component::Normal(std::ffi::OsStr::new("src"));
            let candidate: PathBuf = components.iter().collect::<PathBuf>().with_extension("c");
            if input.join(&candidate).exists() {
                return candidate;
            }
        }
    }

    sibling
}

/// The optional FFI shim paired with a Pancake import: `X.pnk` → `X_ffi.c`,
/// if it exists under `input`.
fn ffi_shim_for_pancake(input: &Path, pnk_path: &Path) -> Option<PathBuf> {
    let stem = pnk_path.file_stem()?.to_str()?;
    let shim = pnk_path.with_file_name(format!("{stem}{PANCAKE_FFI_SUFFIX}"));
    input.join(&shim).is_file().then_some(shim)
}

/// Driver `.c` sources to compile and link alongside a PD's generated unit.
///
/// For each `.h` (separate-driver) import the PD declares, the paired `.c`
/// in the project directory is returned — see [`source_for_header`] for the
/// supported layouts. For each `.pnk` import, the paired `<stem>_ffi.c` FFI
/// shim is returned when it exists. `.c` imports are inlined into the
/// generated unit, so they are not paired.
pub fn paired_driver_sources(fiducia: &Fiducia, pd_name: &str, input: &Path) -> Vec<PathBuf> {
    let Some(program) = fiducia.programs.iter().find(|p| p.pd_name == pd_name) else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for import in &program.program.imports {
        let source = match import {
            Import::CHeader { path, .. } => Some(source_for_header(input, path)),
            Import::PancakeFile { path, .. } => ffi_shim_for_pancake(input, path),
            Import::CFile { .. } | Import::RustFile { .. } => None,
        };
        if let Some(source) = source {
            let source = input.join(source);
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
    }
    sources
}

/// A PD's `.pnk` imports, in import order, joined to `input`. Together they
/// form the PD's one Pancake program.
pub fn pancake_sources(fiducia: &Fiducia, pd_name: &str, input: &Path) -> Vec<PathBuf> {
    fiducia
        .programs
        .iter()
        .find(|p| p.pd_name == pd_name)
        .map(|p| {
            crate::pancake::pancake_imports(&p.program)
                .into_iter()
                .map(|(_, path)| input.join(path))
                .collect()
        })
        .unwrap_or_default()
}

/// Map a Microkit board to the cross-compiler's `-mcpu` value.
///
/// # Errors
///
/// For a board the C backend has no CPU for.
pub fn board_cpu(board: &str) -> Result<&'static str> {
    match board {
        "qemu_virt_aarch64" | "kria_k26" => Ok("cortex-a53"),
        _ => bail!(
            "no cross-compiler CPU known for board `{board}` \
             (supported: qemu_virt_aarch64, kria_k26)"
        ),
    }
}

fn env_path(var: &str) -> Result<PathBuf> {
    match std::env::var(var) {
        Ok(value) => Ok(PathBuf::from(value)),
        Err(err) => bail!("Could not read {var} environment variable: {err}"),
    }
}

/// The cross toolchain and SDK board directory image generation needs,
/// resolved once from the environment.
///
/// | Variable | Description |
/// |----------|-------------|
/// | `GCC` | Full path to the `AArch64` cross-compiler binary |
/// | `LD` | Full path to the `AArch64` cross-linker binary |
/// | `MICROKIT_SDK` | Path to the extracted Microkit SDK |
#[derive(Debug, Clone)]
pub struct Toolchain {
    /// Cross-compiler (also the assembler and the preprocessor for `.pnk`).
    pub gcc: PathBuf,
    /// Cross-linker.
    pub ld: PathBuf,
    /// Microkit board identifier.
    pub board: String,
    /// `$MICROKIT_SDK/board/<board>/<config>`.
    pub board_path: PathBuf,
    /// `-mcpu` value for the board.
    pub cpu: &'static str,
}

impl Toolchain {
    /// Resolve the toolchain for `board`/`config` from `GCC`, `LD` and
    /// `MICROKIT_SDK`.
    ///
    /// # Errors
    ///
    /// A missing variable, an unknown board, or an SDK without that
    /// board/config directory.
    pub fn from_env(board: &str, config: &str) -> Result<Self> {
        let gcc = env_path("GCC")?;
        let ld = env_path("LD")?;
        let cpu = board_cpu(board)?;

        let sdk_dir = env_path("MICROKIT_SDK")?;
        let boards_path = sdk_dir.join("board");
        if !boards_path.is_dir() {
            bail!(
                "SDK directory '{}' does not have a 'board' sub-directory.",
                sdk_dir.display()
            );
        }
        let board_path = boards_path.join(board).join(config);
        if !board_path.exists() {
            bail!("board path '{}' does not exist.", board_path.display());
        }

        Ok(Self {
            gcc,
            ld,
            board: board.to_string(),
            board_path,
            cpu,
        })
    }

    fn run(cmd: &mut Command, what: &str) -> Result<()> {
        let status = cmd
            .status()
            .with_context(|| format!("failed to launch {what}"))?;
        if !status.success() {
            bail!("failed to {what}");
        }
        Ok(())
    }
}

/// Compile a PD's Pancake program into an object file: concatenate and
/// preprocess its `.pnk` imports (`build/gen/<pd>_pancake.pnk`), compile them
/// with `cake --pancake --target=<arm8|riscv> --main_return=true`
/// (`build/<pd>_pnk.S`), and assemble with the cross-compiler
/// (`build/<pd>_pnk.o`). The object is linked into the PD's ELF by
/// [`compile_c_file`].
///
/// `cake` is located through `$CAKE_ML` or `PATH`; see
/// [`crate::pancake::toolchain`].
///
/// # Errors
///
/// A missing `cake`, a preprocessor, cake or assembler failure.
pub fn compile_pancake_unit(
    pd_name: &str,
    pnk_files: &[PathBuf],
    input: &Path,
    gen_dir: &Path,
    tc: &Toolchain,
    out_dir: &Path,
) -> Result<PathBuf> {
    let cake = toolchain::find_cake()?;
    let target = toolchain::pancake_target(&tc.board)?;
    let preprocessed = toolchain::preprocess(pd_name, pnk_files, &[input, gen_dir], gen_dir)?;

    let asm = out_dir.join(format!("{pd_name}_pnk.S"));
    toolchain::compile_to_asm(&cake, &preprocessed, target, &asm)?;

    let object = out_dir.join(format!("{pd_name}_pnk.o"));
    let mut cc = Command::new(&tc.gcc);
    cc.arg(format!("-mcpu={}", tc.cpu))
        .args(["-c", "-x", "assembler-with-cpp"])
        .arg(&asm)
        .arg("-o")
        .arg(&object);
    Toolchain::run(&mut cc, &format!("assemble {}", asm.display()))?;
    Ok(object)
}

/// Compile a C source file and link it into a bare-metal ELF for the given Microkit board.
///
/// Invokes the `AArch64` cross-compiler and linker from `tc` against the
/// Microkit SDK headers and linker script for the board/profile pair.
///
/// # Pipeline
///
/// 1. Compile `file` and each of `extra_sources` → `<out_dir>/<stem>.o`
///    using `-mcpu`, `-nostdlib`, `-ffreestanding`, the SDK include path
///    for the board, and one `-I` per entry in `include_dirs` (the project
///    directory, so generated units can `#include` imported driver headers
///    and sources). `extra_sources` are the separate-driver `.c` files
///    paired with a PD's `.h` imports (e.g. `eth.c` paired with `eth.h`) and
///    the `<stem>_ffi.c` shims paired with its `.pnk` imports.
///    A source already present in `compiled` (from an earlier call in the
///    same build — driver TUs are commonly imported by several PDs) is
///    skipped; its object from that earlier compile is reused as-is.
///    Safe because per-PD compilation is otherwise uniform (same flags, no
///    per-PD defines) — reconsider if that ever changes.
/// 2. Link `file`'s object, every `extra_sources` object and every
///    `extra_objects` entry (pre-built objects such as the PD's Pancake
///    program from [`compile_pancake_unit`]) against `libmicrokit` using
///    `microkit.ld` → `<out_dir>/<stem>.elf`.
///
/// # Errors
///
/// Returns an error if the compiler or the linker exits non-zero.
#[allow(clippy::implicit_hasher)]
pub fn compile_c_file(
    file: &Path,
    tc: &Toolchain,
    include_dirs: &[&Path],
    out_dir: &Path,
    extra_sources: &[PathBuf],
    extra_objects: &[PathBuf],
    compiled: &mut HashSet<PathBuf>,
) -> Result<()> {
    let stem = file.file_stem().unwrap().display().to_string();
    let elf = format!("{}/{stem}.elf", out_dir.display());

    // Compile the generated PD unit and every paired driver source, each to
    // its own object file. The PD object name is keyed by the PD's stem; each
    // driver object is keyed by its own stem (e.g. eth.c → eth.o). They are
    // all linked together into the one ELF.
    let mut objects: Vec<String> = Vec::new();
    for source in std::iter::once(file).chain(extra_sources.iter().map(PathBuf::as_path)) {
        let src_stem = source.file_stem().unwrap().display();
        let object = format!("{}/{src_stem}.o", out_dir.display());

        if compiled.insert(source.to_path_buf()) {
            let mut cc = Command::new(&tc.gcc);
            cc.arg(format!("-mcpu={}", tc.cpu))
                .arg("-mstrict-align")
                .arg("-nostdlib")
                .arg("-ffreestanding")
                .arg("-g")
                .arg("-Wall")
                .arg("-Wno-array-bounds")
                .arg("-Wno-unused-variable")
                .arg("-Wno-unused-function")
                .arg("-Werror")
                .arg(format!("-I{}/include", tc.board_path.display()));
            for dir in include_dirs {
                cc.arg(format!("-I{}", dir.display()));
            }
            cc.arg(format!("-DBOARD_{}", tc.board))
                .arg(format!("{}", source.display()))
                .arg("-c")
                .args(["-o", object.as_str()]);
            Toolchain::run(&mut cc, &format!("compile {}", source.display()))?;
        }
        objects.push(object);
    }
    for object in extra_objects {
        objects.push(object.display().to_string());
    }

    let mut ld = Command::new(&tc.ld);
    ld.arg(format!("-L{}/lib", tc.board_path.display()));
    for object in &objects {
        ld.arg(object.as_str());
    }
    ld.arg("-lmicrokit")
        .arg("-Tmicrokit.ld")
        .args(["-o", elf.as_str()]);
    Toolchain::run(&mut ld, &format!("link {}", file.display()))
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
    system: &mut SystemDescription,
    args: &Args,
    sdk: &Sdk,
) -> Result<()> {
    // Auto-emitted mapping setvars are candidates; keep only those whose
    // symbol exists in the compiled ELF (the loader errors on missing symbols).
    //prune_missing_setvars(system, &search_paths).map_err(anyhow::Error::msg)?;

    build_system(args, sdk, kernel_config, system).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};

    #[test]
    fn board_cpu_is_explicit() {
        assert_eq!(board_cpu("qemu_virt_aarch64").unwrap(), "cortex-a53");
        assert_eq!(board_cpu("kria_k26").unwrap(), "cortex-a53");
        assert!(board_cpu("qemu_virt_riscv64").is_err());
    }

    #[test]
    fn pancake_imports_pair_with_their_ffi_shim() {
        let dir = std::env::temp_dir().join(format!("fic-compile-pair-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pingpong.pnk"), "").unwrap();
        std::fs::write(dir.join("pingpong_ffi.c"), "").unwrap();
        std::fs::write(dir.join("lone.pnk"), "").unwrap();

        let system = parse_system("ProtectionDomain ping(100);").unwrap();
        let program = parse_program(
            r#"import "pingpong.pnk" as io;
import "lone.pnk" as lone;
import "pingpong.pnk" as again;"#,
        )
        .unwrap();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        };

        let shims = paired_driver_sources(&fiducia, "ping", &dir);
        assert_eq!(shims, vec![dir.join("pingpong_ffi.c")]);

        let pnk = pancake_sources(&fiducia, "ping", &dir);
        assert_eq!(
            pnk,
            vec![
                dir.join("pingpong.pnk"),
                dir.join("lone.pnk"),
                dir.join("pingpong.pnk")
            ]
        );
        assert!(pancake_sources(&fiducia, "pong", &dir).is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
