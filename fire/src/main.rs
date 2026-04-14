//! `fire` — build and run a Fiducia project.

use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::Parser;

mod config;
mod fic;
mod qemu;

use config::ProjectConfig;

#[derive(Parser)]
#[command(name = "fire")]
#[command(version)]
#[command(about = "Build and run a Fiducia project on QEMU or hardware")]
#[command(long_about = "\
Reads `project.toml` from PROJECT_DIR, compiles the project to a Microkit \
bootable image via `fic --emit=img`, then launches it on QEMU or hardware \
as configured.

Environment variables:
  FIRE_FIC        Override the path to the `fic` binary
  MICROKIT_SDK    Path to the Microkit SDK (required by fic)
  GCC             AArch64 cross-compiler binary (required by fic)
  LD              AArch64 cross-linker binary (required by fic)")]
struct Cli {
    /// Directory containing `project.toml` (defaults to current directory)
    project_dir: Option<PathBuf>,

    /// Compile the image but do not run it
    #[arg(long)]
    build_only: bool,

    /// Override the output `.img` path
    #[arg(short, long)]
    output: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Resolve project directory
    let project_dir = cli.project_dir.unwrap_or_else(|| PathBuf::from("."));
    let project_dir = project_dir
        .canonicalize()
        .with_context(|| format!("project directory not found: {}", project_dir.display()))?;

    // Parse project.toml
    let toml_path = project_dir.join("project.toml");
    let toml_str = fs::read_to_string(&toml_path)
        .with_context(|| format!("could not read {}", toml_path.display()))?;
    let cfg: ProjectConfig =
        toml::from_str(&toml_str).with_context(|| format!("invalid {}", toml_path.display()))?;

    // Resolve src dir relative to the project.toml location
    let src = project_dir.join(&cfg.project.src);
    let src = src.canonicalize().with_context(|| {
        format!(
            "src directory not found: {} (from project.src = {:?})",
            src.display(),
            cfg.project.src
        )
    })?;

    // Ensure build/ directory exists
    let build_dir = src.join("build");
    if !build_dir.exists() {
        fs::create_dir_all(&build_dir)
            .with_context(|| format!("could not create build dir: {}", build_dir.display()))?;
    }

    // Determine output image path (absolute)
    let img = match cli.output {
        Some(p) => {
            if p.is_absolute() {
                p
            } else {
                std::env::current_dir()?.join(p)
            }
        }
        None => build_dir.join(format!("{}.img", cfg.project.name)),
    };

    // Build
    eprintln!(
        "fire: building {} for {} ({})",
        cfg.project.name, cfg.target.board, cfg.target.profile
    );
    let fic_bin = fic::find_fic();
    fic::invoke_fic(&fic_bin, &src, &cfg.target.board, &cfg.target.profile, &img)?;
    eprintln!("  \u{2713} image: {}", img.display());

    if cli.build_only {
        return Ok(());
    }

    // Run
    match cfg.run.mode.as_str() {
        "qemu" => {
            let qemu_cfg = cfg
                .qemu
                .as_ref()
                .context("run.mode = \"qemu\" requires a [qemu] section in project.toml")?;
            eprintln!("fire: launching qemu-system-aarch64");
            qemu::run_qemu(&qemu_cfg.args, &img)?;
        }
        "hardware" => {
            bail!("hardware deployment is not yet implemented");
        }
        other => bail!("unknown run.mode \"{other}\" (expected: qemu, hardware)"),
    }

    Ok(())
}
