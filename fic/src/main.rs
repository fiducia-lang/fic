//! Fiducia Compiler CLI

use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use fic::lower::lower;
use fic::parser::{
    parse_program, parse_system, Declaration, PdProgram, Project, System,
};
use fic::validate::{self, SourceFile};
use fic::xml::write_system_xml;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

type ProgramSources = HashMap<String, (fic::parser::Program, SourceFile)>;

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version)]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Project directory containing one .fis and .fi files
    input: Option<PathBuf>,

    /// Output file (default: <project>.system for --emit=sdf)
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


/// Discover the single `.fis` and all `.fi` files in a project directory.
fn discover_files(dir: &Path) -> Result<(PathBuf, Vec<PathBuf>)> {
    let entries = fs::read_dir(dir)
        .with_context(|| format!("failed to read directory {}", dir.display()))?;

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
        anyhow::bail!("no .fis file found in project directory");
    }
    if fis_files.len() > 1 {
        let names: Vec<_> = fis_files.iter().map(|p| p.display().to_string()).collect();
        anyhow::bail!("multiple .fis files found: {}", names.join(", "));
    }

    fi_files.sort();
    Ok((fis_files.remove(0), fi_files))
}

/// Parse all `.fi` files, returning PD programs and source maps for validation.
fn parse_programs(
    fi_files: &[PathBuf],
) -> Result<(Vec<PdProgram>, ProgramSources)> {
    let mut programs = Vec::new();
    let mut program_sources = HashMap::new();

    for fi_path in fi_files {
        let content = fs::read_to_string(fi_path)
            .with_context(|| format!("failed to read {}", fi_path.display()))?;

        let pd_name = fi_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let fi_filename = fi_path.display().to_string();

        let program = parse_program(&content).map_err(|errors| {
            let msg = format_parse_errors(&errors, &fi_filename);
            anyhow::anyhow!("{msg}")
        })?;

        program_sources.insert(
            pd_name.clone(),
            (
                program.clone(),
                SourceFile {
                    content,
                    filename: fi_filename,
                },
            ),
        );
        programs.push(PdProgram { pd_name, program });
    }

    Ok((programs, program_sources))
}

/// Convert a non-empty error list into an `anyhow::Error`.
trait IntoResult {
    fn into_result(self) -> Result<()>;
}

impl IntoResult for Vec<fic::parser::ParseError> {
    fn into_result(self) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        let msg: String = self.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        Err(anyhow::anyhow!("{msg}"))
    }
}

/// Parse a project directory: discover files → parse .fis → parse .fi files.
fn parse_project(dir: &Path) -> Result<Project> {
    let (fis_path, fi_files) = discover_files(dir)?;

    let fis_content = fs::read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let system = parse_system(&fis_content).map_err(|errors| {
        anyhow::anyhow!("{}", format_parse_errors(&errors, &fis_filename))
    })?;

    let (programs, _) = parse_programs(&fi_files)?;
    eprintln!("  Parsed 1 system + {} program files", fi_files.len());

    Ok(Project { system, programs })
}

/// Full compilation pipeline: parse → validate → typecheck.
fn compile(dir: &Path) -> Result<Project> {
    let (fis_path, fi_files) = discover_files(dir)?;

    let fis_content = fs::read_to_string(&fis_path)
        .with_context(|| format!("failed to read {}", fis_path.display()))?;
    let fis_filename = fis_path.display().to_string();
    let system = parse_system(&fis_content).map_err(|errors| {
        anyhow::anyhow!("{}", format_parse_errors(&errors, &fis_filename))
    })?;

    let (programs, program_sources) = parse_programs(&fi_files)?;
    eprintln!("  Parsed 1 system + {} program files", fi_files.len());

    let sys_source = SourceFile {
        content: fis_content,
        filename: fis_filename,
    };
    validate::validate(&system, &sys_source, &program_sources).into_result()?;
    eprintln!("  Validated cross-references");

    fic::typecheck::typecheck(&system, &sys_source, &program_sources).into_result()?;
    eprintln!("  Type-checked information flow");

    Ok(Project { system, programs })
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
            "Input must be a project directory, got: {}",
            input.display()
        );
    }

    match cli.emit.as_deref() {
        Some("ast") => {
            let project = parse_project(input)?;
            emit_ast_json(&project, cli.output.as_ref())?;
        }
        Some("sdf") => {
            let project = compile(input)?;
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

            let system = lower(&project.system);
            write_system_xml(&system, out.to_str().context("Invalid output path")?)?;
            println!("Generated SDF: {}", out.display());
        }
        None => {
            let project = compile(input)?;
            println!("Project compiled successfully!");
            print_system_summary(&project.system);
            for pd in &project.programs {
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
