//! Fiducia Compiler CLI

use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use fic::parser::{parse, parse_program, Declaration, ChannelKind, System};
use fic::project::parse_project;
use fic::lower::lower;
use fic::xml::write_system_xml;
use serde::Serialize;
use std::fs;
use std::path::PathBuf;

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version = "0.3.0")]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Input Fiducia file (.fis or .fi) or project directory
    input: Option<PathBuf>,

    /// Output file (default: <input>.system)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Emit type (sdf for XML output)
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
                let kind = match ch.kind {
                    ChannelKind::SyncUni => "sync",
                    ChannelKind::AsyncUni => "async uni",
                    ChannelKind::AsyncBi => "async bi",
                };
                chans.push(format!("{} ({})", ch.name, kind));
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
                .with_context(|| format!("Failed to write output file: {:?}", path))?;
            println!("✓ AST written to {:?}", path);
        }
        None => println!("{}", json),
    }
    Ok(())
}

fn compile_fis(input_file: &PathBuf) -> Result<()> {
    println!("Compiling {:?}...", input_file);

    // Read and parse
    let content = fs::read_to_string(input_file)
        .with_context(|| format!("Failed to read input file: {:?}", input_file))?;

    let filename = input_file.display().to_string();
    let program = parse(&content).map_err(|errors| {
        let msg: String = errors.into_iter()
            .map(|e| e.with_filename(&filename).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::anyhow!("{}", msg)
    })?;

    println!("✓ Parsed successfully!");
    print_system_summary(&program);

    Ok(())
}

fn compile_fi(input_file: &PathBuf) -> Result<()> {
    println!("Compiling {:?}...", input_file);

    let content = fs::read_to_string(input_file)
        .with_context(|| format!("Failed to read input file: {:?}", input_file))?;

    let filename = input_file.display().to_string();
    let program = parse_program(&content).map_err(|errors| {
        let msg: String = errors.into_iter()
            .map(|e| e.with_filename(&filename).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::anyhow!("{}", msg)
    })?;

    println!("✓ Parsed successfully!");
    println!("  - {} imports", program.imports.len());
    println!("  - {} mappings", program.mappings.len());

    Ok(())
}

fn compile_project(dir: &PathBuf) -> Result<()> {
    println!("Compiling project {:?}...", dir);

    let project = parse_project(dir).map_err(|errors| {
        let msg: String = errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n");
        anyhow::anyhow!("{}", msg)
    })?;

    println!("✓ Project parsed successfully!");
    print_system_summary(&project.system);
    for pd in &project.programs {
        println!(
            "  PD {}: {} imports, {} mappings",
            pd.pd_name,
            pd.program.imports.len(),
            pd.program.mappings.len()
        );
    }

    Ok(())
}

fn fi2sdf(input_file: &PathBuf, output_file: Option<&PathBuf>) -> Result<()> {
    println!(
        "Converting {:?} to System Description File (SDF)...",
        input_file
    );

    // Determine output file
    let output = match output_file {
        Some(path) => path.clone(),
        None => {
            let mut out = input_file.clone();
            out.set_extension("system");
            out
        }
    };

    // Read and parse
    let content = fs::read_to_string(input_file)
        .with_context(|| format!("Failed to read input file: {:?}", input_file))?;

    let filename = input_file.display().to_string();
    let program = parse(&content).map_err(|errors| {
        let msg: String = errors.into_iter()
            .map(|e| e.with_filename(&filename).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::anyhow!("{}", msg)
    })?;

    // Lower to System IR
    let system = lower(&program);

    // Generate XML
    write_system_xml(&system, output.to_str().context("Invalid output path")?)?;

    println!("✓ Generated SDF: {:?}", output);
    print_system_summary(&program);

    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // If no input file provided, show help
    let input = match &cli.input {
        Some(path) => path,
        None => {
            use clap::CommandFactory;
            Cli::command().print_help()?;
            std::process::exit(0);
        }
    };

    // Determine input kind
    enum InputKind { Dir, Fis, Fi }

    let kind = if input.is_dir() {
        InputKind::Dir
    } else {
        match input.extension().and_then(|e| e.to_str()) {
            Some("fis") => InputKind::Fis,
            Some("fi") => InputKind::Fi,
            _ => anyhow::bail!("Input must be a .fis file, .fi file, or project directory"),
        }
    };

    match kind {
        InputKind::Dir => match cli.emit.as_deref() {
            Some("ast") => {
                let project = parse_project(input).map_err(|errors| {
                    let msg: String = errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n");
                    anyhow::anyhow!("{}", msg)
                })?;
                emit_ast_json(&project, cli.output.as_ref())?;
            }
            None => compile_project(input)?,
            Some(other) => anyhow::bail!("Unknown emit type '{}'", other),
        },
        InputKind::Fis => match cli.emit.as_deref() {
            Some("sdf") => fi2sdf(input, cli.output.as_ref())?,
            Some("ast") => {
                let content = fs::read_to_string(input)
                    .with_context(|| format!("Failed to read input file: {:?}", input))?;
                let filename = input.display().to_string();
                let system = parse(&content).map_err(|errors| {
                    let msg: String = errors.into_iter()
                        .map(|e| e.with_filename(&filename).to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    anyhow::anyhow!("{}", msg)
                })?;
                emit_ast_json(&system, cli.output.as_ref())?;
            }
            None => compile_fis(input)?,
            Some(other) => anyhow::bail!("Unknown emit type '{}'", other),
        },
        InputKind::Fi => match cli.emit.as_deref() {
            Some("ast") => {
                let content = fs::read_to_string(input)
                    .with_context(|| format!("Failed to read input file: {:?}", input))?;
                let filename = input.display().to_string();
                let program = parse_program(&content).map_err(|errors| {
                    let msg: String = errors.into_iter()
                        .map(|e| e.with_filename(&filename).to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    anyhow::anyhow!("{}", msg)
                })?;
                emit_ast_json(&program, cli.output.as_ref())?;
            }
            Some("sdf") => anyhow::bail!("--emit sdf is only supported for .fis files"),
            None => compile_fi(input)?,
            Some(other) => anyhow::bail!("Unknown emit type '{}'", other),
        },
    }

    Ok(())
}
