//! The image build: [`Image::configure`] sets up the Microkit target,
//! [`Image::build`] generates each PD's C, compiles it with what it links
//! against, and assembles the image.
//!
//! Each PD's program is the generated state machine. A `.c` import is
//! `#include`d into the generated unit (single translation unit); a `.h`
//! import is the separate-driver form: the unit includes the header and the
//! paired sibling `.c` (`paired_driver_sources`) is compiled and linked
//! alongside. Pancake sources become one object per distinct import set
//! (`compile_pancake`); `filib` is built once per image (`compile_filib`)
//! and linked after each.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context, Result};
use microkit_tool::argparse::{Args, RequestedImageType};
use microkit_tool::sdk::Sdk;
use microkit_tool::{build::build_system, sdf::SystemDescription, sel4::Config};

use crate::ast::Import;
use crate::codegen::c::generate;
use crate::foreign::INCLUDE_DIR;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;
use crate::ty::context::TypingContext;

/// A Microkit image to build: the board, the build profile, and the kernel
/// configuration they give.
pub struct Image {
    board: String,
    profile: String,
    args: Args,
    sdk: Sdk,
    /// The kernel configuration, which [`crate::codegen::system::lower`] reads.
    pub config: Config,
}

impl Image {
    /// The target for `board` and `profile`, the image written to `out`.
    pub fn configure(project: &Path, board: String, profile: String, out: PathBuf) -> Result<Self> {
        let build = project.join("build");
        let args = Args {
            sdf_path: PathBuf::new(),
            board: board.clone(),
            config: profile.clone(),
            report_path: build.join("report.txt"),
            capdl_json_path: None,
            viper_output_dir: None,
            output_path: out,
            search_paths: vec![build],
            requested_image_type: RequestedImageType::Unspecified,
            override_kernel: None,
        };
        let sdk = Sdk::discover().unwrap();
        let config = Config::build_kernel_config(&args, &sdk)
            .map_err(|e| anyhow!("unsupported board/profile ({board}/{profile}): {e}"))?;
        Ok(Image {
            board,
            profile,
            args,
            sdk,
            config,
        })
    }

    /// Generate each PD's C into `<project>/build/gen/`, compile it with its
    /// drivers, its Pancake object and `filib`, and assemble the image from
    /// `system`.
    pub fn build(
        &self,
        project: &Path,
        table: &SymbolTable<'_>,
        env: &ConstEnv,
        types: &TypingContext<'_>,
        system: &mut SystemDescription,
    ) -> Result<()> {
        let build = project.join("build");
        let gen_dir = build.join("gen");
        fs::create_dir_all(&gen_dir)
            .with_context(|| format!("failed to create {}", gen_dir.display()))?;
        let files = generate(table, env, types)?;
        for f in &files {
            f.write(&gen_dir)?;
        }
        eprintln!(
            "  \u{2713} Generated {} C file(s) in {}",
            files.len(),
            gen_dir.display()
        );

        let include = project.join(INCLUDE_DIR);
        let include_dirs = [project, &include, &gen_dir];
        let mut compiled = HashSet::new();
        // One object per distinct import set, linked into every PD that
        // imports it; `unit_names` keeps two sets with the same stems
        // (`a/x.pnk`, `b/x.pnk`) in separate files.
        let mut pancake_units: HashMap<Vec<PathBuf>, PathBuf> = HashMap::new();
        let mut unit_names = HashSet::new();
        // Built after the first Pancake object, so a missing `CAKE_ML` is
        // reported before a missing Rust target.
        let mut filib = None;
        for pd in &system.protection_domains {
            let driver_sources = paired_driver_sources(table, &pd.name, project);
            // A PD importing Pancake links its import set's object, then
            // filib after it so the linker resolves its FFI calls.
            let pancake = pancake_sources(table, &pd.name, project);
            let pancake_objects = if pancake.is_empty() {
                Vec::new()
            } else {
                let object = if let Some(object) = pancake_units.get(&pancake) {
                    object.clone()
                } else {
                    let base = pancake_unit_name(&pancake);
                    let mut unit = base.clone();
                    for n in 2.. {
                        if unit_names.insert(unit.clone()) {
                            break;
                        }
                        unit = format!("{base}-{n}");
                    }
                    let object =
                        compile_pancake(&unit, &pancake, &self.board, &include_dirs, &build)?;
                    pancake_units.insert(pancake.clone(), object.clone());
                    object
                };
                let filib = match &filib {
                    Some(lib) => lib,
                    None => filib.insert(compile_filib(&build)?),
                };
                vec![object, filib.clone()]
            };
            compile_c_file(
                &gen_dir.join(format!("{}.c", pd.name)),
                &self.board,
                &self.profile,
                &include_dirs,
                &build,
                &driver_sources,
                &pancake_objects,
                &mut compiled,
            )?;
        }
        generate_image(&self.config, system, &self.args, &self.sdk)
    }
}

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
fn paired_driver_sources(table: &SymbolTable<'_>, pd_name: &str, input: &Path) -> Vec<PathBuf> {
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
fn pancake_sources(table: &SymbolTable<'_>, pd_name: &str, input: &Path) -> Vec<PathBuf> {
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

/// The name a Pancake compilation unit's files take in `build/`: its
/// sources' stems in import order, joined by `+` (`pingpong`, `uart+timer`).
fn pancake_unit_name(sources: &[PathBuf]) -> String {
    sources
        .iter()
        .map(|s| s.file_stem().unwrap_or_default().to_string_lossy())
        .collect::<Vec<_>>()
        .join("+")
}

/// Compile one import set — a PD's Pancake imports — into one object, which
/// every PD importing the same set links.
///
/// Concatenated first: `cml_main` and the `cml_*` pointers are global, so two
/// Pancake objects in one ELF would clash. `--main_return=true` is what makes
/// each `export fun` callable from C. `unit` names the files in `out_dir`.
fn compile_pancake(
    unit: &str,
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
            "{unit}.pnk is Pancake, which needs the CakeML compiler: set CAKE_ML to a \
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
    let joined = out_dir.join(format!("{unit}.pnk"));
    fs::write(&joined, text)?;

    let preprocessed = out_dir.join(format!("{unit}.pnk.i"));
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
        bail!("{unit}.pnk: failed to preprocess");
    }

    let asm = out_dir.join(format!("{unit}.pnk.S"));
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
            "{unit}.pnk: cake failed to compile it:\n{}",
            detail.join("\n")
        );
    }

    let object = out_dir.join(format!("{unit}.pnk.o"));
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
        bail!("{unit}.pnk: failed to assemble {}", asm.display());
    }
    Ok(object)
}

/// `filib`'s sources, embedded so an installed `fic` needs no checkout to build
/// the runtime it links into a PD.
pub const FILIB_SOURCES: [(&str, &str); 2] = [
    ("lib.rs", include_str!("../../filib/src/lib.rs")),
    (
        "microkit_ffi.rs",
        include_str!("../../filib/src/microkit_ffi.rs"),
    ),
];

/// The Rust target a PD's runtime is built for.
const FILIB_TARGET: &str = "aarch64-unknown-none";

/// Build `filib` as a static library for linking into a PD, with `$RUSTC`
/// (else `rustc`). Once per image: every PD gets the same library.
fn compile_filib(out_dir: &Path) -> Result<PathBuf> {
    let src_dir = out_dir.join("filib");
    fs::create_dir_all(&src_dir)?;
    for (name, text) in FILIB_SOURCES {
        fs::write(src_dir.join(name), text)?;
    }

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let lib = out_dir.join("libfilib.a");
    let built = Command::new(&rustc)
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "staticlib",
            "--crate-name",
            "filib",
        ])
        .args([
            "--target",
            FILIB_TARGET,
            "-C",
            "panic=abort",
            "-C",
            "opt-level=2",
        ])
        .arg("-o")
        .arg(&lib)
        .arg(src_dir.join("lib.rs"))
        .output()
        .map_err(|e| anyhow::anyhow!("failed to run {rustc}, needed to build filib: {e}"))?;
    if !built.status.success() {
        let stderr = String::from_utf8_lossy(&built.stderr);
        if stderr.contains("target may not be installed") {
            bail!(
                "building filib needs Rust's {FILIB_TARGET} target: \
                 `rustup target add {FILIB_TARGET}`"
            );
        }
        let detail: Vec<&str> = stderr.lines().take(12).collect();
        bail!("failed to build filib:\n{}", detail.join("\n"));
    }
    Ok(lib)
}

/// Compile a C source file and link it into a bare-metal ELF for the given
/// Microkit board, with `$GCC` and `$LD` against the SDK's headers and linker
/// script (`$MICROKIT_SDK`).
///
/// `extra_sources` are the separate-driver `.c` files paired with a PD's `.h`
/// imports (`eth.c` with `eth.h`), compiled to `<out_dir>/<stem>.o` and linked
/// beside `file`'s object.
///
/// A source already in `compiled` is skipped and its earlier object reused —
/// driver TUs are commonly imported by several PDs. That holds only while
/// per-PD compilation stays uniform (same flags, no per-PD defines).
#[allow(clippy::too_many_lines, clippy::implicit_hasher)]
#[allow(clippy::too_many_arguments)]
fn compile_c_file(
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

/// Generate a bootable Microkit image from a system description and pre-built
/// ELFs.
///
/// Delegates to [`microkit_tool::build`] (needs `$MICROKIT_SDK`), which packs
/// the loader, the seL4 kernel and every PD ELF — located via `search_paths` —
/// into `output`, with a build report at `report`.
fn generate_image(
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
    use super::{pancake_unit_name, FILIB_SOURCES};
    use crate::foreign::pnk::MICROKIT_FFI;
    use std::path::PathBuf;

    #[test]
    fn a_pancake_unit_is_named_after_its_sources_in_import_order() {
        let unit = |paths: &[&str]| {
            pancake_unit_name(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
        };
        assert_eq!(unit(&["demo/pingpong.pnk"]), "pingpong");
        assert_eq!(unit(&["drv/uart.pnk", "timer.pnk"]), "uart+timer");
        assert_eq!(unit(&["timer.pnk", "drv/uart.pnk"]), "timer+uart");
    }

    /// The verifier is told about `MICROKIT_FFI`; `filib` defines them. A name
    /// in one and not the other is a declaration with no definition, or the
    /// reverse.
    #[test]
    fn every_declared_ffi_is_defined_in_filib() {
        let filib: String = FILIB_SOURCES.iter().map(|(_, text)| *text).collect();
        for name in MICROKIT_FFI {
            assert!(
                filib.contains(&format!("pub extern \"C\" fn ffi{name}(")),
                "MICROKIT_FFI declares `{name}` but filib defines no `ffi{name}`"
            );
        }
        let defined = filib.matches("pub extern \"C\" fn ffi").count();
        assert_eq!(
            defined,
            MICROKIT_FFI.len(),
            "filib defines an FFI that MICROKIT_FFI does not declare"
        );
    }
}
