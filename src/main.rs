//! Fiducia Compiler CLI

use std::fs::{read_dir, read_to_string, write};
use std::path::{Path, PathBuf};
use std::process::exit;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser as ClapParser};
use fic::codegen::build::Image;
use serde::Serialize;

use fic::ast::{Fiducia, PdProgram};
use fic::codegen::system::lower;
use fic::emit::c::write as write_c;
use fic::emit::dot::write_dot;
use fic::emit::xta as emit_xta;
use fic::foreign::contract::ContractTable;
use fic::foreign::{export, extract as extract_contracts, load as load_foreign, ForeignModules};
use fic::parser::{format_errors, parse_program, parse_system};
use fic::pass::const_eval::{eval as eval_consts, ConstEnv};
use fic::pass::layout::{layout, VaddrLayout};
use fic::pass::resolve::resolve;
use fic::pass::symtab::build as build_symtab;
use fic::pass::tyctx::build as build_tyctx;
use fic::pass::typecheck::typecheck;
use fic::pass::welltyped::{check_default_recv_free, check_recv_headed, check_tail_rec, check_wf2};
use fic::platform::require_supported;
use fic::symtab::SymbolTable;
use fic::ty::context::TypingContext;
use fic::verify::uppaal::model as uppaal_model;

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
        help = "FORMAT: rawast | ast | c | dot | xta (see --help for details)",
        long_help = "FORMAT:\n\n  \
            rawast  parsed AST as JSON (before name resolution)\n  \
            ast     resolved AST as JSON (after name resolution)\n  \
            c       generated C state machines, one per protection domain\n            \
                    (default: <project>/build/gen/; -o overrides the directory)\n  \
            dot     Graphviz DOT topology graph (default: <project>.dot)\n            \
                    render with: dot -Tpng <project>.dot -o <project>.png\n  \
            xta     UPPAAL model, textual     (default: <project>.xta;\n            \
                    write your own .q query file against the emitted automata;\n            \
                    --layout lays it out as the GUI's XML, <project>.xml)\n\n\
            Without --emit, fic compiles to a Microkit bootable image\n\
            (default: <project>.img; requires --board and --build-profile)."
    )]
    emit: Option<String>,

    /// With --emit=xta: lay the model out and write it as the XML the UPPAAL
    /// GUI opens, instead of the textual form verifyta reads
    #[arg(long, requires = "emit")]
    layout: bool,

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

    let mut fiducia = Fiducia { system, programs };
    let include = write_include(dir, &fiducia)?;
    let foreign = load_foreign(dir, &include, &mut fiducia.programs)?;

    eprintln!(
        "  \u{2713} Parsed 1 system + {} program files + {} foreign module(s)",
        fi_files.len(),
        foreign.len()
    );

    Ok((fiducia, foreign))
}

/// Write `include/gen/` ([`fic::foreign::export`]); return `<project>/include`.
fn write_include(dir: &Path, fiducia: &Fiducia) -> Result<PathBuf> {
    let include = export(dir, fiducia)?;
    if include.join("gen").is_dir() {
        eprintln!(
            "  \u{2713} Wrote the data-layer headers to {}",
            include.join("gen").display()
        );
    }
    Ok(include)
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
    /// Every declared type, lowered: Σ, Γ, event signatures, Φ.
    types: TypingContext<'s>,
    /// Resolved mapping vaddrs plus the declaration-order PD/channel listing.
    layout: VaddrLayout<'s>,
    /// Every Pancake function's contract (`requires`/`ensures`), with the
    /// call sites checked against them.
    contracts: ContractTable,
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
    check_recv_headed(&table)?;
    eprintln!("  \u{2713} Checked process bodies (tail references, default heads, receive-headed handlers)");

    let consts = eval_consts(&table)?;
    if !fiducia.system.structs.is_empty() || !fiducia.system.consts.is_empty() {
        eprintln!(
            "  \u{2713} Evaluated constants ({} structs, {} consts)",
            consts.struct_sizes.len(),
            consts.const_values.len()
        );
    }

    let types = build_tyctx(&table, &consts)?;
    eprintln!("  \u{2713} Built typing context (\u{393}, \u{3a3}, \u{3a6})");

    let layout = layout(&table)?;
    eprintln!("  \u{2713} Resolved mapping vaddrs");

    let contracts = extract_contracts(&table)?;
    for (lang, n) in contracts.function_counts() {
        eprintln!("  \u{2713} Read {n} {lang} contract(s)");
    }

    Ok(Front {
        table,
        consts,
        types,
        layout,
        contracts,
    })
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
    // compile whatever the `@bind` annotations bind.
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

    if cli.layout && cli.emit.as_deref() != Some("xta") {
        bail!("--layout applies to --emit=xta only");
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
            write_c(
                input,
                &front.table,
                &front.consts,
                &front.types,
                cli.output.as_ref(),
            )?;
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
            let nta = uppaal_model(&front.table, &front.consts, &front.contracts)?;
            let ext = if cli.layout { "xml" } else { "xta" };
            let out = output_path(input, ext, cli.output.as_ref());
            emit_xta::write(&nta, &out, cli.layout)?;
            eprintln!("  \u{2713} UPPAAL model written to {}", out.display());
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

            let out = output_path(input, "img", cli.output.as_ref());
            let image = Image::configure(input, board, build_profile, out)?;
            let (fiducia, foreign) = parse(input)?;
            let front = front_end(&fiducia, &foreign)?;
            run_typecheck(&front.table)?;
            maybe_check_wf2(&front.table, &front.layout, cli.allow_wf2_cycles)?;

            let mut system = lower(&image.config, &fiducia, &front.layout)?;
            image.build(
                input,
                &front.table,
                &front.consts,
                &front.types,
                &mut system,
            )?;
        }
        Some(other) => {
            bail!("Unknown emit type '{other}' (expected: rawast, ast, c, dot, xta)")
        }
    }

    Ok(())
}
