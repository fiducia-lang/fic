//! Fiducia Compiler CLI

use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use fic::lower::lower;
use fic::parser::{parse_program, parse_system, Declaration, PdProgram, Fiducia, System};
use fic::typecheck::typecheck;
use fic::validate::validate;
use fic::xml::write_system_xml;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version)]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Fiducia directory containing one .fis and .fi files
    input: Option<PathBuf>,

    /// Output file (default: <Fiducia>.system for --emit=sdf)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Emit type (ast for JSON, sdf for XML output)
    #[arg(long)]
    emit: Option<String>,
}

fn print_system_summary(system: &System) {
    let mut mrs = Vec::new();
    let mut pds = Vec::new();
    let mut chans = Vec::new();

    for decl in &system.declarations {
        match decl {
            Declaration::MemoryRegion(mr) => mrs.push(mr.name.as_str()),
            Declaration::ProtectionDomain(pd) => pds.push(pd.name.as_str()),
            Declaration::Channel(ch) => {
                chans.push(format!("{} ({})", ch.name, ch.kind));
            }
            Declaration::System(_) => {}
        }
    }

    println!("  {} memory regions: {}", mrs.len(), mrs.join(", "));
    println!("  {} protection domains: {}", pds.len(), pds.join(", "));
    println!("  {} channels: {}", chans.len(), chans.join(", "));
}

fn emit_ast_json<T: Serialize>(ast: &T, output: Option<&PathBuf>) -> Result<()> {
    let json = serde_json::to_string_pretty(ast).context("Failed to serialize AST")?;
    match output {
        Some(path) => {
            fs::write(path, &json)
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
        fs::read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;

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
        anyhow::bail!("no .fis file found in Fiducia directory");
    }
    if fis_files.len() > 1 {
        let names: Vec<_> = fis_files.iter().map(|p| p.display().to_string()).collect();
        anyhow::bail!("multiple .fis files found: {}", names.join(", "));
    }

    fi_files.sort();
    Ok((fis_files.remove(0), fi_files))
}

/// Convert a non-empty error list into an `anyhow::Error`.
trait IntoResult {
    fn into_result(self) -> Result<()>;
}

impl IntoResult for Vec<fic::parser::ParseError> {
    fn into_result(mut self) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        for e in &mut self {
            e.resolve_source();
        }
        let msg: String = self
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        Err(anyhow::anyhow!("{msg}"))
    }
}

/// Parse a Fiducia directory: discover files → parse .fis → parse .fi files.
fn parse(dir: &Path) -> Result<Fiducia> {
    let (fis_path, fi_files) = discover_files(dir)?;

    let fis_content = fs::read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let mut system = parse_system(&fis_content)
        .map_err(|errors| anyhow::anyhow!("{}", format_parse_errors(&errors, &fis_filename)))?;
    system.filename = fis_filename;

    let mut programs = Vec::new();

    for fi_path in &fi_files {
        let content = fs::read_to_string(fi_path)
            .with_context(|| format!("failed to read {}", fi_path.display()))?;

        let pd_name = fi_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let fi_filename = fi_path.display().to_string();

        let mut program = parse_program(&content)
            .map_err(|errors| anyhow::anyhow!("{}", format_parse_errors(&errors, &fi_filename)))?;

        program.filename = fi_filename;
        programs.push(PdProgram { pd_name, program });
    }

    eprintln!("  Parsed 1 system + {} program files", fi_files.len());

    Ok(Fiducia { system, programs })
}

/// Full compilation pipeline: parse → validate → typecheck.
fn compile(dir: &Path) -> Result<Fiducia> {
    let mut fiducia = parse(dir)?;

    validate(&fiducia.system, &mut fiducia.programs).into_result()?;
    eprintln!("  Validated cross-references");

    typecheck(&fiducia.system, &fiducia.programs).into_result()?;
    eprintln!("  Type-checked information flow");

    Ok(fiducia)
}

fn format_parse_errors(errors: &[fic::parser::ParseError], filename: &str) -> String {
    errors
        .iter()
        .map(|e| e.clone().with_filename(filename).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let Some(input) = &cli.input else {
        use clap::CommandFactory;
        Cli::command().print_help()?;
        std::process::exit(0);
    };

    if !input.is_dir() {
        anyhow::bail!(
            "Input must be a Fiducia directory, got: {}",
            input.display()
        );
    }

    match cli.emit.as_deref() {
        Some("rawast") => {
            let fiducia = parse(input)?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("ast") => {
            let mut fiducia = parse(input)?;
            validate(&fiducia.system, &mut fiducia.programs).into_result()?;
            emit_ast_json(&fiducia, cli.output.as_ref())?;
        }
        Some("sdf") => {
            let fiducia = compile(input)?;
            let out = if let Some(path) = &cli.output {
                path.clone()
            } else {
                input
                    .join(
                        input
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("output"),
                    )
                    .with_extension("system")
            };

            let system = lower(&fiducia.system);
            write_system_xml(&system, out.to_str().context("Invalid output path")?)?;
            println!("Generated SDF: {}", out.display());
        }
        None => {
            let fiducia = compile(input)?;
            println!("Fiducia compiled successfully!");
            print_system_summary(&fiducia.system);
            for pd in &fiducia.programs {
                println!(
                    "  PD {}: {} imports, {} mappings",
                    pd.pd_name,
                    pd.program.imports.len(),
                    pd.program.mappings.len()
                );
            }
        }
        Some(other) => anyhow::bail!("Unknown emit type '{other}' (expected: ast, sdf)"),
    }

    Ok(())
}
