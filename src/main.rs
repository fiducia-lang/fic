//! Fiducia Compiler CLI

use std::fs::{self, read_dir, read_to_string, write};
use std::path::{Path, PathBuf};
use std::process::exit;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser as ClapParser};
use fic::compile::{compile_c_file, generate_image};
use microkit_tool::sel4::Config;
use serde::Serialize;

use fic::codegen::lower;
use fic::emit::dot::write_dot;
use fic::emit::sdf::lower as lower_sdf;
use fic::emit::xml::write_system_xml;
use fic::parser::ast::System;
use fic::parser::{format_errors, parse_program, parse_system, Fiducia, PdProgram};
use fic::pass::resolve::resolve;
use fic::pass::typecheck::typecheck;
use fic::pass::validate::validate;
use fic::pass::welltyped::check_wf2;
use fic::uppaal::{emit as emit_uppaal, verify as verify_uppaal};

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

    #[arg(
        long,
        value_name = "FORMAT",
        help = "FORMAT: rawast | ast | sdf | dot | xta | img (see --help for details)",
        long_help = "FORMAT:\n\n  \
            rawast  parsed AST as JSON (before validation)\n  \
            ast     validated AST as JSON\n  \
            sdf     SDF IR as XML — debug bridge for Microkit developers\n            \
                    (default: <project>.system)\n  \
            dot     Graphviz DOT topology graph (default: <project>.dot)\n            \
                    render with: dot -Tpng <project>.dot -o <project>.png\n  \
            xta     UPPAAL XTA model           (default: <project>.xml,\n            \
                    plus a sibling <project>.q with `A[] not deadlock`)\n  \
            img     Microkit bootable image     (not yet implemented, see issue #74)"
    )]
    emit: Option<String>,

    #[arg(long)]
    board: Option<String>,

    #[arg(long)]
    build_profile: Option<String>,

    /// Start the LSP server (Language Server Protocol over stdio)
    #[cfg(feature = "lsp")]
    #[arg(long)]
    lsp: bool,

    /// Skip the WF2 acyclic channel dependency check.
    ///
    /// WF2 is a structural over-approximation: it rejects any cyclic channel
    /// dependency graph, including programs that are deadlock-free under a
    /// fair scheduler (e.g. asymmetric dining philosophers, Hoare CSP §2.5.4).
    /// Use this flag when deadlock-freedom is established by an external
    /// authority — typically `verifyta` on the emitted UPPAAL model.
    #[arg(long)]
    allow_wf2_cycles: bool,

    /// Run verifyta on the emitted UPPAAL model and pretty-print results.
    ///
    /// Emits the XTA model (same as --emit=xta), then invokes `verifyta`.
    /// Specify an optional query file; defaults to the companion .q written
    /// alongside the model. Requires $VERIFYTA to point to the verifyta
    /// binary, or verifyta on PATH.
    ///
    ///   fic demo/datadiode --verify
    ///   fic demo/datadiode --verify path/to/custom.q
    #[allow(clippy::option_option)]
    #[arg(long, value_name = "QUERY_FILE")]
    verify: Option<Option<PathBuf>>,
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
fn parse(dir: &Path) -> Result<Fiducia> {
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

    eprintln!(
        "  \u{2713} Parsed 1 system + {} program files",
        fi_files.len()
    );

    Ok(Fiducia { system, programs })
}

/// Full compilation pipeline: parse → resolve → validate → typecheck.
///
/// WF2 (acyclicity) is **not** run here because some emit paths (e.g. `--emit=xta`)
/// intentionally operate on cyclic systems for formal verification purposes.
/// Call [`check_wf2`] explicitly in emit paths that target the Microkit runtime.
fn compile(dir: &Path) -> Result<Fiducia> {
    let mut fiducia = parse(dir)?;

    resolve(&fiducia.programs)?;
    eprintln!("  \u{2713} Resolved names");

    validate(&fiducia.system, &mut fiducia.programs)?;
    eprintln!("  \u{2713} Validated cross-references");

    typecheck(&fiducia.system, &fiducia.programs)?;
    eprintln!("  \u{2713} Type-checked information flow");

    Ok(fiducia)
}

/// Run WF2 unless the caller passed `--allow-wf2-cycles`.
fn maybe_check_wf2(system: &System, skip: bool) -> Result<()> {
    if !skip {
        check_wf2(system)?;
        eprintln!("  \u{2713} Checked channel dependency acyclicity (WF2)");
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn main() -> Result<()> {
    let cli = Cli::parse();

    #[cfg(feature = "lsp")]
    if cli.lsp {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(fic::lsp::run());
        return Ok(());
    }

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

    match cli.emit.as_deref() {
        Some("rawast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            let fiducia = parse(input)?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("ast") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            let mut fiducia = parse(input)?;
            validate(&fiducia.system, &mut fiducia.programs)?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("sdf") => {
            let fiducia = compile(input)?;
            maybe_check_wf2(&fiducia.system, cli.allow_wf2_cycles)?;
            let out = output_path(input, "system", cli.output.as_ref());
            let ir = lower_sdf(&fiducia);
            write_system_xml(&ir, out.to_str().context("invalid output path")?)?;
            eprintln!("  \u{2713} SDF IR written to {}", out.display());
        }
        Some("dot") => {
            // Inspection path — WF2 is intentionally skipped (no deployment target).
            let fiducia = compile(input)?;
            let out = output_path(input, "dot", cli.output.as_ref());
            write_dot(&fiducia, out.to_str().context("invalid output path")?)?;
            eprintln!("  \u{2713} DOT graph written to {}", out.display());
        }
        Some("xta") => {
            let fiducia = compile(input)?;
            let out = output_path(input, "xml", cli.output.as_ref());
            emit_uppaal(&fiducia, out.to_str().context("invalid output path")?)?;
            eprintln!("  \u{2713} UPPAAL model written to {}", out.display());
            eprintln!(
                "  \u{2713} UPPAAL queries written to {}",
                out.with_extension("q").display()
            );
        }
        Some("img") => {
            let sdk_env = std::env::var("MICROKIT_SDK");

            let sdk_dir = match sdk_env {
                Ok(ref value) => Path::new(value),
                Err(err) => {
                    println!("Could not read MICROKIT_SDK environment variable: {err}");
                    return Ok(());
                }
            };

            if !sdk_dir.exists() {
                eprintln!(
                    "Error: SDK directory '{}' does not exist.",
                    sdk_dir.display()
                );
                std::process::exit(1);
            }
            let board = cli
                .board
                .ok_or_else(|| anyhow!("--emit=img requires --board <BOARD>"))?;
            let build_profile = cli
                .build_profile
                .ok_or_else(|| anyhow!("--emit=img requires --build-profile <PROFILE>"))?;

            let config = Config::from_board_profile(&board, &build_profile, sdk_dir)
                .map_err(|e| anyhow!("unsupported board/profile ({board}/{build_profile}): {e}"))?;
            let fiducia = compile(input)?;
            maybe_check_wf2(&fiducia.system, cli.allow_wf2_cycles)?;
            let out = output_path(input, "img", cli.output.as_ref());

            let mut system = lower(&config, &fiducia);
            let build_path = input.join("build");
            fs::create_dir_all(&build_path)
                .with_context(|| format!("failed to create {}", build_path.display()))?;

            for pd in system.protection_domains.as_slice() {
                compile_c_file(
                    input.join(format!("{}.c", pd.name)).as_path(),
                    &board,
                    &build_profile,
                )?;
            }
            let search_paths = vec![input.join("build")];
            generate_image(
                &config,
                &board,
                &build_profile,
                &mut system,
                search_paths,
                &out.to_string_lossy().to_string(),
                &input
                    .join("build")
                    .join("report.txt")
                    .to_string_lossy()
                    .to_string(),
            )?;
        }
        None => {
            if let Some(ref query_arg) = cli.verify {
                // --verify [QUERY_FILE]: emit XTA then run verifyta.
                let fiducia = compile(input)?;
                let out = output_path(input, "xml", cli.output.as_ref());
                let query_path = query_arg.as_ref().map(PathBuf::as_path);
                verify_uppaal(
                    &fiducia,
                    out.to_str().context("invalid output path")?,
                    query_path,
                )?;
            } else {
                let fiducia = compile(input)?;
                maybe_check_wf2(&fiducia.system, cli.allow_wf2_cycles)?;
            }
        }
        Some(other) => bail!("Unknown emit type '{other}' (expected: ast, sdf, dot, xta, img)"),
    }

    Ok(())
}
