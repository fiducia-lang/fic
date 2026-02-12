//! Fiducia Compiler CLI

use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use fic::lower::lower;
use fic::parser::System;
use fic::project::parse_project;
use fic::xml::write_system_xml;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

use fic::parser::Declaration;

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

fn compile_project(dir: &Path) -> Result<()> {
    println!("Compiling project {}...", dir.display());

    let project = parse_project(dir).map_err(|errors| {
        let msg: String = errors
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::anyhow!("{msg}")
    })?;

    println!("Project parsed successfully!");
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

fn emit_sdf(dir: &Path, output: Option<&PathBuf>) -> Result<()> {
    println!(
        "Converting {} to System Description File (SDF)...",
        dir.display()
    );

    let project = parse_project(dir).map_err(|errors| {
        let msg: String = errors
            .iter()
            .map(std::string::ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        anyhow::anyhow!("{msg}")
    })?;

    let out = if let Some(path) = output {
        path.clone()
    } else {
        dir.join(
            dir.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("output"),
        )
        .with_extension("system")
    };

    let system = lower(&project.system);
    write_system_xml(&system, out.to_str().context("Invalid output path")?)?;

    println!("Generated SDF: {}", out.display());
    print_system_summary(&project.system);

    Ok(())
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
            let project = parse_project(input).map_err(|errors| {
                let msg: String = errors
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n");
                anyhow::anyhow!("{msg}")
            })?;
            emit_ast_json(&project, cli.output.as_ref())?;
        }
        Some("sdf") => emit_sdf(input, cli.output.as_ref())?,
        None => compile_project(input)?,
        Some(other) => anyhow::bail!("Unknown emit type '{other}' (expected: ast, sdf)"),
    }

    Ok(())
}
