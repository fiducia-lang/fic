//! The image build, [`Image`].
//!
//! Each PD's program is the generated state machine. A `.c` import is
//! `#include`d into the generated unit (single translation unit); a `.h`
//! import is the separate-driver form: the unit includes the header and the
//! paired sibling `.c` (`paired_driver_sources`) is compiled and linked
//! alongside. Every other `.c` in the project goes into one archive,
//! `build/libproject.a` (`project_sources`), linked after the PD's objects:
//! ld takes only the members that define a symbol still missing, so a driver
//! reaches the C it calls without the `.fi` importing it. Two archived files
//! defining one symbol are no error: ld takes the first member it needs.
//! Pancake sources become one object per distinct import set,
//! linked into every PD that imports it (`compile_pancake`). `filib`, fic's
//! PD runtime, is linked into every PD with the unit first, its ring calls
//! hidden from the drivers and the Pancake (`runtime.rs`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context, Result};
use microkit_tool::argparse::{Args, RequestedImageType};
use microkit_tool::sdk::Sdk;
use microkit_tool::{build::build_system, sdf::SystemDescription, sel4::Config};

use crate::base::PdId;
use crate::c_backend::generate;
use crate::ccfg::System;
use crate::foreign::{ForeignKind, ForeignModules, Link, INCLUDE_DIR};
use crate::tast::{Tast, TyEnv};

use super::runtime;

/// A Microkit image to build: the board, the build profile, and the kernel
/// configuration they give.
pub struct Image {
    board: String,
    profile: String,
    args: Args,
    sdk: Sdk,
    /// The kernel configuration, which [`super::to_sdf`] reads.
    pub config: Config,
    /// Searched after the project's own include path (`fic -I`).
    includes: Vec<PathBuf>,
}

impl Image {
    /// The target for `board` and `profile`, the image written to `out`;
    /// C is compiled with `includes` after the project's include path.
    pub fn configure(
        project: &Path,
        board: String,
        profile: String,
        out: PathBuf,
        includes: Vec<PathBuf>,
    ) -> Result<Self> {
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
            includes,
        })
    }

    /// Generate each PD's C into `<project>/build/gen/`, compile it with its
    /// drivers, its Pancake object and `filib`, and assemble the image from
    /// `system`.
    pub fn build(
        &self,
        project: &Path,
        tast: &Tast,
        ccfg: &System,
        foreign: &ForeignModules,
        system: &mut SystemDescription,
    ) -> Result<()> {
        let tenv = &tast.tenv;
        let build = project.join("build");
        let gen_dir = build.join("gen");
        fs::create_dir_all(&gen_dir)
            .with_context(|| format!("failed to create {}", gen_dir.display()))?;
        let files = generate(tast, ccfg, foreign)?;
        for f in &files {
            f.write(&gen_dir)?;
        }
        eprintln!(
            "  \u{2713} Generated {} C file(s) in {}",
            files.len(),
            gen_dir.display()
        );

        let include = project.join(INCLUDE_DIR);
        let mut include_dirs = vec![project, include.as_path(), gen_dir.as_path()];
        include_dirs.extend(self.includes.iter().map(PathBuf::as_path));
        let mut compiled = HashSet::new();
        // `unit_names` keeps two import sets with the same stems
        // (`a/x.pnk`, `b/x.pnk`) in separate files.
        let mut pancake_units: HashMap<Vec<PathBuf>, PathBuf> = HashMap::new();
        let mut unit_names = HashSet::new();
        // Every PD prints through it.
        let filib = runtime::write_filib(&build)?;
        let tools = Toolchain::from_env(&self.board, &self.profile)?;
        // C's memory routines, which every PD links too.
        let mem = tools.compile_runtime(&runtime::write_mem(&build)?)?;
        let links = tenv
            .pds
            .iter_enumerated()
            .flat_map(|(id, _)| foreign.linked(id));
        let sources = project_sources(project, links)?;
        let archive = tools.archive(&sources, project, &include_dirs, &build, &mut compiled)?;
        for (id, pd) in tenv.pds.iter_enumerated() {
            let files = foreign.linked(id);
            let driver_sources = paired_driver_sources(files, project);
            let pancake = pancake_sources(files, project);
            // The file that works this PD's rings, first in its unit.
            let ring = ring_source(tenv, id, project);
            let unit_sources: Vec<PathBuf> = ring.iter().chain(&pancake).cloned().collect();
            let objects = if unit_sources.is_empty() {
                Vec::new()
            } else {
                let object = if let Some(object) = pancake_units.get(&unit_sources) {
                    object.clone()
                } else {
                    let base = pancake_unit_name(&unit_sources);
                    let mut unit = base.clone();
                    for n in 2.. {
                        if unit_names.insert(unit.clone()) {
                            break;
                        }
                        unit = format!("{base}-{n}");
                    }
                    let object = compile_pancake(
                        &unit,
                        ring.as_deref(),
                        &pancake,
                        &self.board,
                        &include_dirs,
                        &build,
                    )?;
                    pancake_units.insert(unit_sources, object.clone());
                    object
                };
                vec![object]
            };
            compile_c_file(
                project,
                &tools,
                &gen_dir.join(format!("{}.c", pd.name)),
                &include_dirs,
                &build,
                &driver_sources,
                &objects,
                archive.as_deref(),
                &mem,
                &filib,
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

/// The `.c` sources linked beside a PD's unit: each `.h` import's pair (see
/// [`source_for_header`]) and each `.pnk` import's FFI shims. A `.c` import
/// is inlined into the unit instead.
fn paired_driver_sources(files: &[Link], input: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    for file in files {
        let path = &file.path;
        let c = match file.kind {
            ForeignKind::CHeader => input.join(source_for_header(input, path)),
            // Its shims, one `ffi<name>` per `@<name>`, in a sibling `.c`.
            ForeignKind::Pancake => {
                let c = input.join(path.with_extension("c"));
                if !c.exists() {
                    continue;
                }
                c
            }
            // An inlined `.c` is `#include`d by the unit, not compiled apart.
            ForeignKind::CSource => continue,
        };
        if !sources.contains(&c) {
            sources.push(c);
        }
    }
    sources
}

/// The `.pnk` files a PD imports, on disk, in import order.
fn pancake_sources(files: &[Link], input: &Path) -> Vec<PathBuf> {
    let mut sources = Vec::new();
    for file in files {
        if file.kind == ForeignKind::Pancake {
            let pnk = input.join(&file.path);
            if !sources.contains(&pnk) {
                sources.push(pnk);
            }
        }
    }
    sources
}

/// The Pancake file that works a ring of `pd` (`by "ring.pnk"`), on disk:
/// one for the system, by `rast`'s rule.
fn ring_source(tenv: &TyEnv, pd: PdId, input: &Path) -> Option<PathBuf> {
    tenv.chans
        .iter()
        .filter(|ch| ch.end(pd).is_some())
        .find_map(|ch| ch.buffer.as_ref()?.by.as_ref())
        .map(|by| input.join(by))
}

/// The project's own C for the archive: every `.c` under `project` but
/// `build/` and dot-directories, less what a PD's unit or link takes
/// already (a `.c` import, inlined; a `.pnk` import's shims). Sorted, so the
/// archive is the same on every build.
fn project_sources<'a>(
    project: &Path,
    links: impl Iterator<Item = &'a Link>,
) -> Result<Vec<PathBuf>> {
    let canonical = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let taken: HashSet<PathBuf> = links
        .filter_map(|link| match link.kind {
            ForeignKind::CSource => Some(project.join(&link.path)),
            ForeignKind::Pancake => Some(project.join(link.path.with_extension("c"))),
            ForeignKind::CHeader => None,
        })
        .map(|p| canonical(&p))
        .collect();
    let mut sources = Vec::new();
    c_files(project, &project.join("build"), &mut sources)?;
    sources.retain(|s| !taken.contains(&canonical(s)));
    sources.sort();
    Ok(sources)
}

/// Every `.c` under `dir`, into `out`, but under `skip` and dot-directories.
fn c_files(dir: &Path, skip: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if path != skip && !entry.file_name().to_string_lossy().starts_with('.') {
                c_files(&path, skip, out)?;
            }
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "c") {
            out.push(path);
        }
    }
    Ok(())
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
///
/// `ring`, the file that works the PD's rings, is in the same object for
/// the same reason, but preprocessed apart and put first: it is compiled
/// as it was proved, whatever an import defines.
fn compile_pancake(
    unit: &str,
    ring: Option<&Path>,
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

    let preprocess = |source: &Path, to: &Path| -> Result<String> {
        let mut cpp = Command::new(&gcc);
        cpp.args(["-E", "-P", "-x", "c", "-nostdinc"]);
        for dir in include_dirs {
            cpp.arg(format!("-I{}", dir.display()));
        }
        if !cpp.arg(source).arg("-o").arg(to).status()?.success() {
            bail!("{}: failed to preprocess", source.display());
        }
        Ok(fs::read_to_string(to)?)
    };
    let mut program = String::new();
    if let Some(ring) = ring {
        program.push_str(&preprocess(ring, &out_dir.join(format!("{unit}.ring.i")))?);
    }
    if !sources.is_empty() {
        program.push_str(&preprocess(
            &joined,
            &out_dir.join(format!("{unit}.imports.i")),
        )?);
    }
    let preprocessed = out_dir.join(format!("{unit}.pnk.i"));
    fs::write(&preprocessed, program)?;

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

/// The cross compiler and linker (`$GCC`, `$LD`) and the board's directory
/// in the SDK (`$MICROKIT_SDK`) every PD's C is built against.
struct Toolchain {
    cc: PathBuf,
    ld: PathBuf,
    board: String,
    board_path: PathBuf,
    /// The `debug` profile: units report a notification no arm took.
    debug: bool,
}

impl Toolchain {
    fn from_env(board: &str, profile: &str) -> Result<Self> {
        let cc = match std::env::var("GCC") {
            Ok(value) => PathBuf::from(value),
            Err(err) => bail!("Could not read GCC environment variable: {err}"),
        };
        let ld = match std::env::var("LD") {
            Ok(value) => PathBuf::from(value),
            Err(err) => bail!("Could not read LD environment variable: {err}"),
        };
        let sdk_dir = match std::env::var("MICROKIT_SDK") {
            Ok(value) => PathBuf::from(value),
            Err(err) => bail!("Could not read MICROKIT_SDK environment variable: {err}"),
        };
        let boards_path = sdk_dir.join("board");
        if !boards_path.is_dir() {
            bail!(
                "SDK directory '{}' does not have a 'board' sub-directory.",
                sdk_dir.display()
            );
        }
        let board_path = boards_path.join(board).join(profile);
        if !board_path.exists() {
            bail!("board path '{}' does not exist.", board_path.display());
        }
        Ok(Toolchain {
            cc,
            ld,
            board: board.to_string(),
            board_path,
            debug: profile == "debug",
        })
    }

    /// Compile fic's own runtime C, `source`, to an object beside it. At
    /// `-O2`, whatever a project's C gets: every copy in a PD runs through
    /// it. `-fno-tree-loop-distribute-patterns` keeps GCC from turning a
    /// copying loop into a call to the routine it is the body of.
    fn compile_runtime(&self, source: &Path) -> Result<PathBuf> {
        let object = source.with_extension("o");
        let status = Command::new(&self.cc)
            .arg(format!("-mcpu={}", cpu_for(&self.board)))
            .arg("-mstrict-align")
            .arg("-nostdlib")
            .arg("-ffreestanding")
            .arg("-O2")
            .arg("-fno-tree-loop-distribute-patterns")
            .arg("-Wall")
            .arg("-Werror")
            .arg(source)
            .arg("-c")
            .arg("-o")
            .arg(&object)
            .status()
            .with_context(|| format!("failed to run {}", self.cc.display()))?;
        if !status.success() {
            bail!("failed to compile {}", source.display());
        }
        Ok(object)
    }

    /// Compile `source` to `object`, unless `compiled` has it already —
    /// driver TUs are commonly linked by several PDs. That holds only while
    /// per-PD compilation stays uniform (same flags, no per-PD defines).
    fn compile(
        &self,
        source: &Path,
        object: &Path,
        include_dirs: &[&Path],
        compiled: &mut HashSet<PathBuf>,
    ) -> Result<()> {
        if !compiled.insert(source.to_path_buf()) {
            return Ok(());
        }
        if let Some(dir) = object.parent() {
            fs::create_dir_all(dir)
                .with_context(|| format!("failed to create {}", dir.display()))?;
        }
        let mut cc = Command::new(&self.cc);
        cc.arg(format!("-mcpu={}", cpu_for(&self.board)))
            .arg("-mstrict-align")
            .arg("-nostdlib")
            .arg("-ffreestanding")
            .arg("-g")
            .arg("-Wall")
            .arg("-Wno-array-bounds")
            .arg("-Wno-unused-variable")
            .arg("-Wno-unused-function")
            .arg("-Werror")
            .arg(format!("-I{}/include", self.board_path.display()));
        for dir in include_dirs {
            cc.arg(format!("-I{}", dir.display()));
        }
        if self.debug {
            cc.arg("-DFIC_DEBUG");
        }
        let status = cc
            .arg(format!("-DBOARD_{}", self.board))
            .arg(source)
            .arg("-c")
            .arg("-o")
            .arg(object)
            .status()
            .with_context(|| format!("failed to run {}", self.cc.display()))?;
        if !status.success() {
            bail!("failed to compile {}", source.display());
        }
        Ok(())
    }

    /// `<out_dir>/libproject.a` of `sources`, each its [`object_for`];
    /// `None` when there are none. Rewritten whole, so a deleted source
    /// leaves no member behind.
    fn archive(
        &self,
        sources: &[PathBuf],
        project: &Path,
        include_dirs: &[&Path],
        out_dir: &Path,
        compiled: &mut HashSet<PathBuf>,
    ) -> Result<Option<PathBuf>> {
        if sources.is_empty() {
            return Ok(None);
        }
        let archive = out_dir.join("libproject.a");
        match fs::remove_file(&archive) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("failed to remove {}", archive.display()));
            }
            _ => {}
        }
        let ar = runtime::sibling(&self.ld, "ar")?;
        let mut command = Command::new(&ar);
        command.arg("rcs").arg(&archive);
        for source in sources {
            let object = object_for(source, project, out_dir);
            self.compile(source, &object, include_dirs, compiled)?;
            command.arg(object);
        }
        let status = command
            .status()
            .with_context(|| format!("failed to run {}", ar.display()))?;
        if !status.success() {
            bail!(
                "failed to archive the project's C into {}",
                archive.display()
            );
        }
        Ok(Some(archive))
    }
}

/// A driver source's object: `<out_dir>/obj/` then its path in `project`
/// (or its absolute path, outside it), so no two sources share one, nor
/// one a PD's unit.
fn object_for(source: &Path, project: &Path, out_dir: &Path) -> PathBuf {
    let rel = source.strip_prefix(project).unwrap_or(source);
    let rel: PathBuf = rel
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    out_dir.join("obj").join(rel).with_extension("o")
}

/// Compile a PD's unit `file` and link it into a bare-metal ELF for the
/// board, against the SDK's linker script.
///
/// `extra_sources` are the separate-driver `.c` files paired with a PD's `.h`
/// imports (`eth.c` with `eth.h`), each compiled to its own [`object_for`]
/// and linked beside `file`'s object, `<out_dir>/<stem>.o`; `extra_objects`
/// are built elsewhere (the PD's Pancake); `archive` is the project's other C.
#[allow(clippy::implicit_hasher, clippy::too_many_arguments)]
fn compile_c_file(
    project: &Path,
    tools: &Toolchain,
    file: &Path,
    include_dirs: &[&Path],
    out_dir: &Path,
    extra_sources: &[PathBuf],
    extra_objects: &[PathBuf],
    archive: Option<&Path>,
    mem: &Path,
    filib: &Path,
    compiled: &mut HashSet<PathBuf>,
) -> Result<()> {
    let stem = file.file_stem().unwrap().display().to_string();
    let elf = out_dir.join(format!("{stem}.elf"));

    // The generated unit to `<out_dir>/<pd>.o`, every paired driver source
    // to its own path under `obj/`, all linked into the one ELF.
    let unit = out_dir.join(format!("{stem}.o"));
    tools.compile(file, &unit, include_dirs, compiled)?;
    let mut drivers = Vec::new();
    for source in extra_sources {
        let object = object_for(source, project, out_dir);
        tools.compile(source, &object, include_dirs, compiled)?;
        drivers.push(object);
    }

    // The unit with the runtime first, its ring calls hidden from the rest.
    let core = runtime::core(&unit, mem, filib, &tools.ld)?;
    let mut ld = Command::new(&tools.ld);
    ld.arg(format!("-L{}/lib", tools.board_path.display()))
        .arg(&core)
        .args(&drivers)
        .args(extra_objects);
    // After every object, so ld knows what is still missing.
    if let Some(archive) = archive {
        ld.arg(archive);
    }
    let linked = ld
        .arg("-lmicrokit")
        .arg("-Tmicrokit.ld")
        .arg("-o")
        .arg(&elf)
        .status()
        .with_context(|| format!("failed to run {}", tools.ld.display()))?;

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
    build_system(args, sdk, kernel_config, system).map_err(anyhow::Error::msg)
}

#[cfg(test)]
mod tests {
    use super::{object_for, pancake_unit_name};
    use std::path::{Path, PathBuf};

    #[test]
    fn a_driver_object_is_named_by_its_path_not_its_stem() {
        let (project, build) = (Path::new("/p"), Path::new("/p/build"));
        assert_eq!(
            object_for(Path::new("/p/c/copy.c"), project, build),
            Path::new("/p/build/obj/c/copy.o")
        );
        assert_ne!(
            object_for(Path::new("/p/a/x.c"), project, build),
            object_for(Path::new("/p/b/x.c"), project, build)
        );
        assert_eq!(
            object_for(Path::new("/lib/x.c"), project, build),
            Path::new("/p/build/obj/lib/x.o")
        );
    }

    #[test]
    fn a_pancake_unit_is_named_after_its_sources_in_import_order() {
        let unit = |paths: &[&str]| {
            pancake_unit_name(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
        };
        assert_eq!(unit(&["demo/pingpong.pnk"]), "pingpong");
        assert_eq!(unit(&["drv/uart.pnk", "timer.pnk"]), "uart+timer");
        assert_eq!(unit(&["timer.pnk", "drv/uart.pnk"]), "timer+uart");
    }
}
