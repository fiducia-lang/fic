//! C file compilation and Microkit image generation.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Result};
use microkit_tool::argparse::Args;
use microkit_tool::sdk::Sdk;
use microkit_tool::{build::build_system, sdf::SystemDescription, sel4::Config};

use crate::ast::Import;
use crate::symtab::SymbolTable;
//use crate::codegen::prune_missing_setvars;

/// Top-level directory names conventionally used to hold public headers,
/// paired with a sibling `src/` directory holding the matching `.c`.
const HEADER_DIR_NAMES: &[&str] = &["include", "header", "headers", "c", "inc"];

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

/// Driver `.c` sources to compile and link alongside a PD's generated unit.
///
/// For each `.h` (separate-driver) import the PD declares, the paired `.c`
/// in the project directory is returned — see [`source_for_header`] for the
/// supported layouts. `.c` imports are inlined into the generated unit,
/// so they are not paired.
pub fn paired_driver_sources(table: &SymbolTable<'_>, pd_name: &str, input: &Path) -> Vec<PathBuf> {
    let Some(program) = table.program(pd_name) else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for import in &program.ast().imports {
        let c = match import {
            Import::CHeader { path, .. } => input.join(source_for_header(input, path)),
            // A Pancake import's FFI shims — one `ffi<name>` per `@<name>` it
            // calls — live in a sibling `.c`, when it has any.
            Import::PancakeFile { path, .. } => {
                let c = input.join(path.with_extension("c"));
                if !c.exists() {
                    continue;
                }
                c
            }
            _ => continue,
        };
        if !sources.contains(&c) {
            sources.push(c);
        }
    }
    sources
}

/// The `.pnk` files a PD imports, on disk, in import order.
pub fn pancake_sources(table: &SymbolTable<'_>, pd_name: &str, input: &Path) -> Vec<PathBuf> {
    let Some(program) = table.program(pd_name) else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for import in &program.ast().imports {
        if let Import::PancakeFile { path, .. } = import {
            let pnk = input.join(path);
            if !sources.contains(&pnk) {
                sources.push(pnk);
            }
        }
    }
    sources
}

/// The `-mcpu` a board's cores take (empty: the compiler's default).
fn cpu_for(board: &str) -> &'static str {
    match board {
        "qemu_virt_aarch64" | "kria_k26" => "cortex-a53",
        _ => "",
    }
}

/// Compile a PD's Pancake imports into one object for its ELF.
///
/// The sources are concatenated first: `cml_main` and the `cml_*` memory
/// pointers are global, so two separately compiled Pancake objects in one ELF
/// would clash. The cross compiler preprocesses them (they `#include` the
/// generated `<project>_types.pnk`), then `$CAKE_ML --pancake --target=arm8
/// --main_return=true` compiles them — `--main_return` is what makes each
/// `export fun` callable from C — and the result is assembled. Every
/// intermediate is kept under `out_dir` as `<pd>.pnk.{i,S,o}`: the `.pnk.o`
/// name cannot collide with a PD's `<pd>.o` or an import's `<stem>.o`.
pub fn compile_pancake(
    pd_name: &str,
    sources: &[PathBuf],
    board: &str,
    include_dirs: &[&Path],
    out_dir: &Path,
) -> Result<PathBuf> {
    let gcc = match std::env::var("GCC") {
        Ok(value) => PathBuf::from(value),
        Err(err) => bail!("Could not read GCC environment variable: {err}"),
    };
    let Ok(cake) = std::env::var("CAKE_ML") else {
        bail!(
            "{pd_name} imports Pancake, which needs the CakeML compiler: set CAKE_ML to a \
             `cake` binary, rev 3440 or later (see CONTRIBUTING.md)"
        );
    };

    let mut text = String::new();
    for source in sources {
        let src = fs::read_to_string(source)
            .map_err(|e| anyhow::anyhow!("failed to read {}: {e}", source.display()))?;
        text.push_str(&src);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    let joined = out_dir.join(format!("{pd_name}.pnk"));
    fs::write(&joined, text)?;

    let preprocessed = out_dir.join(format!("{pd_name}.pnk.i"));
    let mut cpp = Command::new(&gcc);
    cpp.args(["-E", "-P", "-x", "c", "-nostdinc"]);
    for dir in include_dirs {
        cpp.arg(format!("-I{}", dir.display()));
    }
    if !cpp
        .arg(&joined)
        .arg("-o")
        .arg(&preprocessed)
        .status()?
        .success()
    {
        bail!("{pd_name}: failed to preprocess its Pancake sources");
    }

    let asm = out_dir.join(format!("{pd_name}.pnk.S"));
    let compiled = Command::new(&cake)
        .args(["--pancake", "--target=arm8", "--main_return=true"])
        .stdin(File::open(&preprocessed)?)
        .stdout(File::create(&asm)?)
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| anyhow::anyhow!("failed to run CAKE_ML ({cake}): {e}"))?;
    if !compiled.status.success() {
        // cake reports some errors on stdout, which went to the .S file.
        let stdout = fs::read_to_string(&asm).unwrap_or_default();
        let stderr = String::from_utf8_lossy(&compiled.stderr);
        let detail: Vec<&str> = stderr.lines().chain(stdout.lines()).take(12).collect();
        bail!(
            "{pd_name}: cake failed to compile its Pancake sources:\n{}",
            detail.join("\n")
        );
    }

    let object = out_dir.join(format!("{pd_name}.pnk.o"));
    let mut asm_cc = Command::new(&gcc);
    let cpu = cpu_for(board);
    if !cpu.is_empty() {
        asm_cc.arg(format!("-mcpu={cpu}"));
    }
    if !asm_cc
        .args(["-c", "-x", "assembler-with-cpp"])
        .arg(&asm)
        .arg("-o")
        .arg(&object)
        .status()?
        .success()
    {
        bail!("{pd_name}: failed to assemble {}", asm.display());
    }
    Ok(object)
}

/// Compile a C source file and link it into a bare-metal ELF for the given Microkit board.
///
/// Invokes the `AArch64` cross-compiler (`$GCC`) and linker (`$LD`) against the
/// Microkit SDK headers and linker script for the specified board/profile pair.
///
/// # Pipeline
///
/// 1. Compile `file` and each of `extra_sources` → `<out_dir>/<stem>.o`
///    using `-mcpu`, `-nostdlib`, `-ffreestanding`, the SDK include path
///    for the board, and one `-I` per entry in `include_dirs` (the project
///    directory, so generated units can `#include` imported driver headers
///    and sources). `extra_sources` are the separate-driver `.c` files
///    paired with a PD's `.h` imports (e.g. `eth.c` paired with `eth.h`).
///    A source already present in `compiled` (from an earlier call in the
///    same build — driver TUs are commonly imported by several PDs) is
///    skipped; its object from that earlier compile is reused as-is.
///    Safe because per-PD compilation is otherwise uniform (same flags, no
///    per-PD defines) — reconsider if that ever changes.
/// 2. Link `file`'s object plus every `extra_sources` object against
///    `libmicrokit` using `microkit.ld` → `<out_dir>/<stem>.elf`.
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
#[allow(clippy::too_many_lines, clippy::implicit_hasher)]
#[allow(clippy::too_many_arguments)]
pub fn compile_c_file(
    file: &Path,
    board: &String,
    config: &String,
    include_dirs: &[&Path],
    out_dir: &Path,
    extra_sources: &[PathBuf],
    extra_objects: &[PathBuf],
    compiled: &mut HashSet<PathBuf>,
) -> Result<()> {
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

    let cpu = cpu_for(board);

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
            let mut cc = std::process::Command::new(cc_dir);
            cc.arg(format!("-mcpu={cpu}"))
                .arg("-mstrict-align")
                .arg("-nostdlib")
                .arg("-ffreestanding")
                .arg("-g")
                .arg("-Wall")
                .arg("-Wno-array-bounds")
                .arg("-Wno-unused-variable")
                .arg("-Wno-unused-function")
                .arg("-Werror")
                .arg(format!("-I{}/include", board_path.display()));
            for dir in include_dirs {
                cc.arg(format!("-I{}", dir.display()));
            }
            let status = cc
                .arg(format!("-DBOARD_{board}"))
                .arg(format!("{}", source.display()))
                .arg("-c")
                .args(["-o", object.as_str()])
                .spawn()
                .map_err(anyhow::Error::new)?
                .wait()
                .map_err(anyhow::Error::new)?;

            if !status.success() {
                bail!("failed to compile {}", source.display());
            }
        }
        objects.push(object);
    }

    let mut ld = std::process::Command::new(ld_dir);
    ld.arg(format!("-L{}/lib", board_path.display()));
    for object in &objects {
        ld.arg(object.as_str());
    }
    // Objects built elsewhere, e.g. the PD's CakeML-compiled Pancake.
    for object in extra_objects {
        ld.arg(object);
    }
    let linked = ld
        .arg("-lmicrokit")
        .arg("-Tmicrokit.ld")
        .args(["-o", elf.as_str()])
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
    system: &mut SystemDescription,
    args: &Args,
    sdk: &Sdk,
) -> Result<()> {
    // Auto-emitted mapping setvars are candidates; keep only those whose
    // symbol exists in the compiled ELF (the loader errors on missing symbols).
    //prune_missing_setvars(system, &search_paths).map_err(anyhow::Error::msg)?;

    build_system(args, sdk, kernel_config, system).map_err(anyhow::Error::msg)
}
