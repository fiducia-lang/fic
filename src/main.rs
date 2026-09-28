//! Fiducia Compiler CLI

use std::collections::{HashMap, HashSet};
use std::fs::{self, read_dir, read_to_string, write};
use std::path::{Path, PathBuf};
use std::process::exit;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser as ClapParser};
use fic::backend::backend::Generatable;
use fic::backend::llvm::LLVMContext;
use fic::compile::{compile_c_file, generate_image, paired_driver_sources};
use fic::fir::flatten;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetTriple,
};
use inkwell::OptimizationLevel;
use microkit_tool::argparse::Args;
use microkit_tool::sel4::Config;
use serde::Serialize;

use fic::ast::{Fiducia, ForeignModules, PdProgram};
use fic::codegen::lower;
use fic::emit::c::generate as generate_c;
use fic::emit::dot::write_dot;
use fic::parser::{format_errors, parse_foreign, parse_program, parse_system, Diagnostic};
use fic::pass::const_eval::{eval as eval_consts, ConstEnv};
use fic::pass::layout::{layout, VaddrLayout};
use fic::pass::resolve::resolve;
use fic::pass::symtab::build as build_symtab;
use fic::pass::tyctx::build as build_tyctx;
use fic::pass::typecheck::typecheck;
use fic::pass::welltyped::{check_default_recv_free, check_tail_rec, check_wf2};
use fic::platform::require_supported;
use fic::symtab::SymbolTable;
use fic::uppaal::emit as emit_uppaal;

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version)]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Fiducia directory containing one .fis and .fi files
    input: Option<PathBuf>,

    /// Output file path (overrides the default for each emit mode)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Emit an intermediate representation instead of the default
    /// Microkit bootable image
    #[arg(
        long,
        value_name = "FORMAT",
        help = "FORMAT: rawast | ast | c | sdf | dot | xta (see --help for details)",
        long_help = "FORMAT:\n\n  \
            rawast  parsed AST as JSON (before name resolution)\n  \
            ast     resolved AST as JSON (after name resolution)\n  \
            c       generated C state machines, one per protection domain\n            \
                    (default: <project>/build/gen/; -o overrides the directory)\n  \
            sdf     SDF IR as XML — debug bridge for Microkit developers\n            \
                    (default: <project>.system)\n  \
            dot     Graphviz DOT topology graph (default: <project>.dot)\n            \
                    render with: dot -Tpng <project>.dot -o <project>.png\n  \
            xta     UPPAAL XTA model           (default: <project>.xml;\n            \
                    write your own .q query file against the emitted automata)\n\n\
            Without --emit, fic compiles to a Microkit bootable image\n\
            (default: <project>.img; requires --board and --build-profile)."
    )]
    emit: Option<String>,

    /// Run the front-end only (parse, resolve, layout, typecheck, WF2)
    /// without producing any artifact
    #[arg(long, conflicts_with = "emit")]
    check: bool,

    /// Microkit board identifier (required for image generation)
    #[arg(long)]
    board: Option<String>,

    /// Microkit build profile: debug | release (required for image generation)
    #[arg(long)]
    build_profile: Option<String>,

    /// Skip the WF2 acyclic channel dependency check.
    ///
    /// WF2 is a structural over-approximation: it rejects any cyclic channel
    /// dependency graph, including programs that are deadlock-free under a
    /// fair scheduler (e.g. asymmetric dining philosophers, Hoare CSP §2.5.4).
    /// Use this flag when deadlock-freedom is established by an external
    /// authority — typically `verifyta` on the emitted UPPAAL model.
    #[arg(long)]
    allow_wf2_cycles: bool,

    /// Target platform to compile for (e.g. `microkit`).
    ///
    /// Omit to compile whatever the `@bind(...)` annotations bind (platform
    /// -agnostic). When given, the platform must be one `fic` supports, else
    /// compilation is rejected. Entry points are not passed on the CLI — each
    /// platform's are defined in `platform.rs`.
    #[arg(long)]
    platform: Option<String>,
}

fn output_path(input: &Path, ext: &str, override_path: Option<&PathBuf>) -> PathBuf {
    if let Some(path) = override_path {
        path.clone()
    } else {
        input
            .join(
                input
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("output"),
            )
            .with_extension(ext)
    }
}

fn emit_ast_json<T: Serialize>(ast: &T, output: Option<&PathBuf>) -> Result<()> {
    let json = serde_json::to_string_pretty(ast).context("Failed to serialize AST")?;
    match output {
        Some(path) => {
            write(path, &json)
                .with_context(|| format!("Failed to write output file: {}", path.display()))?;
            println!("AST written to {}", path.display());
        }
        None => println!("{json}"),
    }
    Ok(())
}

/// Discover the single `.fis` and all `.fi` files in a Fiducia directory.
fn discover_files(dir: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let entries =
        read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;

    let mut fis_files = Vec::new();
    let mut fi_files = Vec::new();

    for entry in entries {
        let entry = entry.context("failed to read directory entry")?;
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("fis") => fis_files.push(path),
            Some("fi") => fi_files.push(path),
            _ => {}
        }
    }

    if fis_files.is_empty() {
        bail!("no .fis file found in Fiducia directory");
    }
    if fis_files.len() > 1 {
        let names: Vec<_> = fis_files.iter().map(|p| p.display().to_string()).collect();
        bail!("multiple .fis files found: {}", names.join(", "));
    }

    fi_files.sort();
    Ok((fis_files.remove(0), fi_files))
}

/// Parse a Fiducia directory: discover files → parse .fis → parse .fi files.
fn parse(dir: &Path) -> Result<(Fiducia, ForeignModules)> {
    let (fis_path, fi_files) = discover_files(dir)?;

    let fis_content = read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let mut system = parse_system(&fis_content)
        .map_err(|errors| anyhow!("{}", format_errors(&errors, &fis_filename)))?;
    system.filename = fis_filename;

    let mut programs = Vec::new();

    for fi_path in &fi_files {
        let content = read_to_string(fi_path)
            .with_context(|| format!("failed to read {}", fi_path.display()))?;

        let pd_name = fi_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let fi_filename = fi_path.display().to_string();

        let mut program = parse_program(&content)
            .map_err(|errors| anyhow!("{}", format_errors(&errors, &fi_filename)))?;

        program.filename = fi_filename;
        programs.push(PdProgram { pd_name, program });
    }

    let foreign = load_imports(dir, &mut programs)?;

    eprintln!(
        "  \u{2713} Parsed 1 system + {} program files + {} foreign module(s)",
        fi_files.len(),
        foreign.len()
    );

    Ok((Fiducia { system, programs }, foreign))
}

/// Load every file the programs import — once per distinct file — into a
/// [`ForeignModules`] store, recording on each `Import` the normalised path
/// it resolved to. Runs after every program is parsed and before any pass:
/// the passes stay pure functions of their inputs, and the import
/// declarations of *all* programs are known before any file is loaded, so
/// a header two programs share is read once.
///
/// A missing or unreadable file, or one libclang cannot load, is reported
/// at the `import` that names it, in the style of a parse error.
fn load_imports(dir: &Path, programs: &mut [PdProgram]) -> Result<ForeignModules> {
    let mut modules = ForeignModules::new();
    for pd in programs {
        let file = pd.program.filename.clone();
        for import in &mut pd.program.imports {
            let written = import.path().to_path_buf();
            let span = import.span().clone();
            let report = |msg: String| {
                let mut diag = Diagnostic::at(msg, span.clone(), file.clone());
                diag.resolve_source(); // load the .fi so the snippet shows line:col
                anyhow!("{}", format_errors(&[diag], &file))
            };
            let source = read_to_string(dir.join(&written)).map_err(|err| {
                report(format!(
                    "import \"{}\": cannot read the file: {err}",
                    written.display()
                ))
            })?;
            let (file, path) = resolve_import(dir, &written).map_err(|err| {
                report(format!(
                    "import \"{}\": cannot resolve the path: {err}",
                    written.display()
                ))
            })?;
            if !modules.contains(&path) {
                let module = parse_foreign(&source, &file, path.clone(), import.lang())
                    .map_err(|err| report(format!("import \"{}\": {err}", written.display())))?;
                modules.insert(module);
            }
            import.set_resolved(path);
        }
    }
    Ok(modules)
}

/// Where an import's file really is, and its identity: canonicalise
/// (resolving `.`, `..`, symlinks and, on a case-insensitive filesystem, the
/// on-disk casing) — that absolute path is what the reader hands libclang,
/// so the file's own `#include "sibling.h"`s resolve — then strip the (also
/// canonicalised) project directory back off for the identity, which is
/// project-relative and carries no machine-specific prefix. A file outside
/// the project keeps its canonical absolute path as its identity.
fn resolve_import(dir: &Path, written: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    let file = fs::canonicalize(dir.join(written))?;
    let root = fs::canonicalize(dir)?;
    let identity = file
        .strip_prefix(&root)
        .map_or_else(|_| file.clone(), Path::to_path_buf);
    Ok((file, identity))
}

/// Everything the front end knows about a project once it has passed the
/// declaration-level passes. Borrows the [`Fiducia`] it was built from, so
/// it is computed in the same scope right after [`parse`]:
///
/// ```ignore
/// let (fiducia, foreign) = parse(input)?;
/// let front = front_end(&fiducia, &foreign)?;
/// ```
struct Front<'s> {
    /// What every name denotes — built once, read by every later pass.
    table: SymbolTable<'s>,
    /// Folded constants and struct sizes.
    consts: ConstEnv,
    /// Resolved mapping vaddrs plus the declaration-order PD/channel listing.
    layout: VaddrLayout<'s>,
}

/// Run the front end in order — declare (symbol table), define (resolve),
/// evaluate constants, build the typing context, lay out vaddrs — printing
/// the standard messages.
/// Information-flow typing and WF2 are separate steps ([`run_typecheck`],
/// [`maybe_check_wf2`]) because not every emit target runs them.
fn front_end<'s>(fiducia: &'s Fiducia, foreign: &'s ForeignModules) -> Result<Front<'s>> {
    let table = build_symtab(fiducia, foreign)?;
    eprintln!("  \u{2713} Built symbol table");

    resolve(&table)?;
    eprintln!("  \u{2713} Resolved names");

    check_tail_rec(&table)?;
    check_default_recv_free(&table)?;
    eprintln!("  \u{2713} Checked process bodies (tail references, default heads)");

    let consts = eval_consts(&table)?;
    if !fiducia.system.structs.is_empty() || !fiducia.system.consts.is_empty() {
        eprintln!(
            "  \u{2713} Evaluated constants ({} structs, {} consts)",
            consts.struct_sizes.len(),
            consts.const_values.len()
        );
    }

    // Dropped until the judgement pass over bodies consumes it.
    let _types = build_tyctx(&table, &consts)?;
    eprintln!("  \u{2713} Built typing context (\u{393}, \u{3a3}, \u{3a6})");

    let layout = layout(&table)?;
    eprintln!("  \u{2713} Resolved mapping vaddrs");

    Ok(Front {
        table,
        consts,
        layout,
    })
}

/// Write the generated C sources to `<dir>/build/gen/` (or `out_dir`)
/// and return the directory they were written to.
///
/// The C target is Microkit: kernel entry points are selected by
/// `@bind(microkit.init)` / `@bind(microkit.notified)` (see
/// [`fic::platform::microkit`]), which `generate_c` resolves per PD.
fn write_generated_c(
    dir: &Path,
    table: &SymbolTable<'_>,
    env: &ConstEnv,
    out_dir: Option<&PathBuf>,
) -> Result<PathBuf> {
    // Microkit ABI: every PD with a program must bind both `microkit.init`
    // and `microkit.notified`. `generate_c` enforces this per PD (its
    // `EntryPoints::resolve` errors on a missing binding); pure verification
    // paths (`--emit=xta`) go through the lenient lowering instead.
    let gen_dir = out_dir.cloned().unwrap_or_else(|| dir.join("build/gen"));
    fs::create_dir_all(&gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;
    let files = generate_c(table, env)?;
    for f in &files {
        write(gen_dir.join(&f.name), &f.content)
            .with_context(|| format!("failed to write {}", gen_dir.join(&f.name).display()))?;
    }
    eprintln!(
        "  \u{2713} Generated {} C file(s) in {}",
        files.len(),
        gen_dir.display()
    );
    Ok(gen_dir)
}

/// Run WF2 unless the caller passed `--allow-wf2-cycles`.
fn maybe_check_wf2(table: &SymbolTable<'_>, layout: &VaddrLayout, skip: bool) -> Result<()> {
    if !skip {
        check_wf2(table, layout)?;
        eprintln!("  \u{2713} Checked channel dependency acyclicity (WF2)");
    }
    Ok(())
}

/// Type-check information flow, printing the standard message.
fn run_typecheck(table: &SymbolTable<'_>) -> Result<()> {
    typecheck(table)?;
    eprintln!("  \u{2713} Type-checked information flow");
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn main() -> Result<()> {
    let cli = Cli::parse();

    let Some(input) = &cli.input else {
        Cli::command().print_help()?;
        exit(0);
    };

    if !input.is_dir() {
        bail!(
            "Input must be a Fiducia directory, got: {}",
            input.display()
        );
    }

    // An explicit --platform must name a platform fic supports; absent, we
    // compile whatever the `@bind` annotations bind (#200).
    if let Some(platform) = &cli.platform {
        require_supported(platform)?;
    }

    // --check: front-end only, no artifact.
    if cli.check {
        let (fiducia, foreign) = parse(input)?;
        let front = front_end(&fiducia, &foreign)?;
        run_typecheck(&front.table)?;
        maybe_check_wf2(&front.table, &front.layout, cli.allow_wf2_cycles)?;
        return Ok(());
    }

    match cli.emit.as_deref() {
        Some("rawast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            // Pre-resolve: dumps exactly what was parsed, no validation at all.
            let (fiducia, _) = parse(input)?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("ast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            // Resolve/layout still run (so out-of-space/overlap/misaligned
            // vaddrs are caught here too), but layout never writes its
            // results back onto the AST, so the dumped JSON always shows
            // exactly the vaddrs the user wrote, nothing derived.
            let (fiducia, foreign) = parse(input)?;
            let _front = front_end(&fiducia, &foreign)?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("c") => {
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            write_generated_c(input, &front.table, &front.consts, cli.output.as_ref())?;
        }
        Some("dot") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            let out = output_path(input, "dot", cli.output.as_ref());
            write_dot(
                &fiducia,
                &front.layout,
                out.to_str().context("invalid output path")?,
            )?;
            eprintln!("  \u{2713} DOT graph written to {}", out.display());
        }
        Some("xta") => {
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            let out = output_path(input, "xml", cli.output.as_ref());
            emit_uppaal(
                &front.table,
                &front.consts,
                out.to_str().context("invalid output path")?,
            )?;
            eprintln!("  \u{2713} UPPAAL model written to {}", out.display());
        }
        Some("llvm") => {
            let board = cli.board.ok_or_else(|| {
                anyhow!(
                    "image generation requires --board <BOARD> \
                     (use --check to validate without building)"
                )
            })?;
            let build_profile = cli.build_profile.ok_or_else(|| {
                anyhow!(
                    "image generation requires --build-profile <PROFILE> \
                     (use --check to validate without building)"
                )
            })?;

            let args = Args {
                sdf_path: Path::new("").to_path_buf(),
                board: board.clone(),
                config: build_profile.clone(),
                report_path: input.join("build").join("report.txt"),
                capdl_json_path: None,
                viper_output_dir: None,
                output_path: output_path(input, "img", cli.output.as_ref()),
                search_paths: vec![input.join("build")],
                requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
                override_kernel: None,
            };
            let sdk = microkit_tool::sdk::Sdk::discover().unwrap();
            let config = Config::build_kernel_config(&args, &sdk)
                .map_err(|e| anyhow!("unsupported board/profile ({board}/{build_profile}): {e}"))?;
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            maybe_check_wf2(&front.table, &front.layout, cli.allow_wf2_cycles)?;

            let mut system = lower(&config, &fiducia, &front.layout)?;
            let build_path = input.join("build");
            fs::create_dir_all(&build_path)
                .with_context(|| format!("failed to create {}", build_path.display()))?;

            Target::initialize_all(&InitializationConfig::default());
            let opt = OptimizationLevel::None;
            let reloc = RelocMode::DynamicNoPic;
            let model = CodeModel::Default;
            let target = Target::from_name("aarch64").unwrap();
            let target_machine = target
                .create_target_machine(
                    &TargetTriple::create("aarch64-none-elf"),
                    "",
                    "",
                    opt,
                    reloc,
                    model,
                )
                .unwrap();

            let orchestrations = flatten(&fiducia).unwrap();
            for orchestration in orchestrations {
                let context = inkwell::context::Context::create();
                let mut con = LLVMContext {
                    context: &context,
                    builder: context.create_builder(),
                    module: context.create_module(orchestration.pd_name.as_str()),
                    functions: HashMap::new(),
                    current_fn: None,
                    current_pd: fiducia
                        .programs
                        .iter()
                        .find(|a| a.pd_name == orchestration.pd_name)
                        .unwrap(),
                    cfunctions: HashMap::new(),
                };
                orchestration.codegen(&mut con);
                con.module
                    .print_to_file(build_path.join(format!("{}.ll", &orchestration.pd_name)))
                    .unwrap();
                target_machine.write_to_file(
                    &con.module,
                    FileType::Object,
                    build_path
                        .join(format!("{}.1.o", &orchestration.pd_name))
                        .as_path(),
                );
            }
        }
        // Default: compile to a Microkit bootable image.
        None => {
            let board = cli.board.ok_or_else(|| {
                anyhow!(
                    "image generation requires --board <BOARD> \
                     (use --check to validate without building)"
                )
            })?;
            let build_profile = cli.build_profile.ok_or_else(|| {
                anyhow!(
                    "image generation requires --build-profile <PROFILE> \
                     (use --check to validate without building)"
                )
            })?;

            let search_paths = vec![input.join("build")];
            let out = output_path(input, "img", cli.output.as_ref());
            let args = Args {
                sdf_path: Path::new("").to_path_buf(),
                board: board.clone(),
                config: build_profile.clone(),
                report_path: input.join("build").join("report.txt"),
                capdl_json_path: None,
                viper_output_dir: None,
                output_path: out,
                search_paths,
                requested_image_type: microkit_tool::argparse::RequestedImageType::Unspecified,
                override_kernel: None,
            };

            let sdk = microkit_tool::sdk::Sdk::discover().unwrap();
            let config = Config::build_kernel_config(&args, &sdk)
                .map_err(|e| anyhow!("unsupported board/profile ({board}/{build_profile}): {e}"))?;
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            maybe_check_wf2(&front.table, &front.layout, cli.allow_wf2_cycles)?;

            let mut system = lower(&config, &fiducia, &front.layout)?;
            let build_path = input.join("build");
            fs::create_dir_all(&build_path)
                .with_context(|| format!("failed to create {}", build_path.display()))?;

            // Each PD's program is the generated state machine. A `.c`
            // import is #include'd into the generated unit (single
            // translation unit); a `.h` import is the separate-driver form —
            // the unit #includes the header and the paired sibling `.c`
            // (e.g. eth.h → eth.c) is compiled and linked alongside. The
            // project directory joins the include path either way.
            let gen_dir = write_generated_c(input, &front.table, &front.consts, None)?;
            let mut compiled = HashSet::new();
            for pd in system.protection_domains.as_slice() {
                let driver_sources = paired_driver_sources(&front.table, &pd.name, input);
                compile_c_file(
                    gen_dir.join(format!("{}.c", pd.name)).as_path(),
                    &board,
                    &build_profile,
                    &[input, &gen_dir],
                    &build_path,
                    &driver_sources,
                    &mut compiled,
                )?;
            }
            generate_image(&config, &mut system, &args, &sdk)?;
        }
        Some(other) => {
            bail!("Unknown emit type '{other}' (expected: rawast, ast, c, sdf, dot, xta)")
        }
    }

    Ok(())
}
