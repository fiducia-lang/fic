//! Fiducia Compiler CLI

use antlr4rust::common_token_stream::CommonTokenStream;
use antlr4rust::input_stream::InputStream;
use antlr4rust::tree::ParseTreeWalker;
use anyhow::{Context, Result};
use clap::Parser as ClapParser;
use fic::lower::LoweringPass;
use fic::parser::{FiduciaContextType, FiduciaLexer, FiduciaParser};
use fic::xml::write_system_xml;
use std::fs;
use std::path::PathBuf;

#[derive(ClapParser)]
#[command(name = "fic")]
#[command(version = "0.3.0")]
#[command(about = "Fiducia language compiler for seL4 Microkit systems", long_about = None)]
struct Cli {
    /// Input Fiducia file (.fis)
    input: Option<PathBuf>,

    /// Output file (default: <input>.system)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Emit type (sdf for XML output)
    #[arg(long)]
    emit: Option<String>,
}

fn compile(input_file: &PathBuf) -> Result<()> {
    println!("Compiling {:?}...", input_file);

    // Read input file
    let content = fs::read_to_string(input_file)
        .with_context(|| format!("Failed to read input file: {:?}", input_file))?;

    // Parse
    let input_stream = InputStream::new(content.as_str());
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let tree = parser
        .program()
        .map_err(|e| anyhow::anyhow!("Parse error: {:?}", e))?;

    // Lower to System IR
    let lowering = LoweringPass::new();
    let lowering = ParseTreeWalker::<FiduciaContextType, _>::walk(Box::new(lowering), &*tree)?;

    println!("✓ Compilation successful!");
    println!(
        "  - {} memory regions",
        lowering.system.memory_regions.len()
    );
    println!(
        "  - {} protection domains",
        lowering.system.protection_domains.len()
    );
    println!("  - {} channels", lowering.system.channels.len());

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

    // Read input file
    let content = fs::read_to_string(input_file)
        .with_context(|| format!("Failed to read input file: {:?}", input_file))?;

    // Parse
    let input_stream = InputStream::new(content.as_str());
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let tree = parser
        .program()
        .map_err(|e| anyhow::anyhow!("Parse error: {:?}", e))?;

    // Lower to System IR
    let lowering = LoweringPass::new();
    let lowering = ParseTreeWalker::<FiduciaContextType, _>::walk(Box::new(lowering), &*tree)?;

    // Generate XML
    write_system_xml(
        &lowering.system,
        output.to_str().context("Invalid output path")?,
    )?;

    println!("✓ Generated SDF: {:?}", output);
    println!(
        "  - {} memory regions",
        lowering.system.memory_regions.len()
    );
    println!(
        "  - {} protection domains",
        lowering.system.protection_domains.len()
    );
    println!("  - {} channels", lowering.system.channels.len());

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

    // Validate input file extension
    if !input
        .extension()
        .map_or(false, |ext| ext == "fis" || ext == "fi")
    {
        anyhow::bail!("Error: Input file must be a Fiducia program ending with .fis or .fi");
    }

    match cli.emit.as_deref() {
        Some("sdf") => {
            fi2sdf(input, cli.output.as_ref())?;
        }
        None => {
            compile(input)?;
        }
        Some(other) => {
            anyhow::bail!("Error: Unknown emit type '{}'", other);
        }
    }

    Ok(())
}
