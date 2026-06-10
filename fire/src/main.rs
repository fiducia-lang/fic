//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

mod config;
mod fic;
mod qemu;
mod verify;

use config::ProjectConfig;

#[derive(Parser)]
#[command(name = "fire")]
#[command(version)]
#[command(about = "Build, run, and verify Fiducia projects")]
#[command(long_about = "\
Subcommands:
  run     Build a Microkit image and launch it on QEMU or hardware
  verify  Emit a UPPAAL model and run verifyta on it

Environment variables (run):
  FIRE_FIC        Override the path to the `fic` binary
  MICROKIT_SDK    Path to the Microkit SDK (required by fic)
  GCC             AArch64 cross-compiler binary (required by fic)
  LD              AArch64 cross-linker binary (required by fic)

Environment variables (verify):
  FIRE_FIC        Override the path to the `fic` binary
  VERIFYTA        Path to the verifyta binary (falls back to PATH)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build a Microkit image and launch it on QEMU or hardware.
    ///
    /// Reads `project.toml` from PROJECT_DIR, compiles via `fic --emit=img`,
    /// then launches on QEMU or hardware as configured.
    Run {
        /// Directory containing `project.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Compile the image but do not run it
        #[arg(long)]
        build_only: bool,

        /// Override the output `.img` path
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Emit a UPPAAL model via `fic --emit=xta` and run `verifyta` on it.
    ///
    /// Reads `project.toml` from PROJECT_DIR to locate the source directory,
    /// emits `build/<name>.xml` + `build/<name>.q`, then runs verifyta and
    /// pretty-prints per-query PASS/FAIL results.
    Verify {
        /// Directory containing `project.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Override the query file (defaults to the companion `.q` emitted by fic)
        #[arg(short, long, value_name = "QUERY_FILE")]
        query: Option<PathBuf>,
    },
}

fn resolve_project(project_dir: Option<PathBuf>) -> Result<(PathBuf, ProjectConfig)> {
    let project_dir = project_dir.unwrap_or_else(|| PathBuf::from("."));
    let project_dir = project_dir
        .canonicalize()
        .with_context(|| format!("project directory not found: {}", project_dir.display()))?;

    let toml_path = project_dir.join("project.toml");
    let toml_str = fs::read_to_string(&toml_path)
        .with_context(|| format!("could not read {}", toml_path.display()))?;
    let cfg: ProjectConfig =
        toml::from_str(&toml_str).with_context(|| format!("invalid {}", toml_path.display()))?;

    Ok((project_dir, cfg))
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Run {
            project_dir,
            build_only,
            output,
        } => {
            let (project_dir, cfg) = resolve_project(project_dir)?;

            let src = project_dir.join(&cfg.project.src);
            let src = src.canonicalize().with_context(|| {
                format!(
                    "src directory not found: {} (from project.src = {:?})",
                    src.display(),
                    cfg.project.src
                )
            })?;

            let build_dir = src.join("build");
            if !build_dir.exists() {
                fs::create_dir_all(&build_dir).with_context(|| {
                    format!("could not create build dir: {}", build_dir.display())
                })?;
            }

            let img = match output {
                Some(p) => {
                    if p.is_absolute() {
                        p
                    } else {
                        std::env::current_dir()?.join(p)
                    }
                }
                None => build_dir.join(format!("{}.img", cfg.project.name)),
            };

            eprintln!(
                "fire: building {} for {} ({})",
                cfg.project.name, cfg.run.target.board, cfg.run.target.profile
            );
            let fic_bin = fic::find_fic();
            fic::invoke_fic(
                &fic_bin,
                &src,
                &cfg.run.target.board,
                &cfg.run.target.profile,
                &img,
                cfg.run.target.sdk.as_deref(),
                cfg.run.target.gcc.as_deref(),
                cfg.run.target.ld.as_deref(),
            )?;
            eprintln!("  \u{2713} image: {}", img.display());

            if build_only {
                return Ok(());
            }

            match cfg.run.mode.as_str() {
                "qemu" => {
                    eprintln!("fire: launching qemu-system-aarch64");
                    qemu::run_qemu(&cfg.run.args, &img)?;
                }
                "hardware" => {
                    bail!("hardware deployment is not yet implemented");
                }
                other => bail!("unknown run.mode \"{other}\" (expected: qemu, hardware)"),
            }
        }

        Command::Verify { project_dir, query } => {
            let (project_dir, cfg) = resolve_project(project_dir)?;

            let src = project_dir.join(&cfg.project.src);
            let src = src.canonicalize().with_context(|| {
                format!(
                    "src directory not found: {} (from project.src = {:?})",
                    src.display(),
                    cfg.project.src
                )
            })?;

            let build_dir = src.join("build");
            if !build_dir.exists() {
                fs::create_dir_all(&build_dir).with_context(|| {
                    format!("could not create build dir: {}", build_dir.display())
                })?;
            }

            let xml_out = build_dir.join(format!("{}.xml", cfg.project.name));
            let query_path = query.as_deref();

            eprintln!("fire: verifying {}", cfg.project.name);
            let (verifyta_path, extra_args) = match cfg.verify.as_ref() {
                Some(v) => (v.path.as_deref(), v.args.as_slice()),
                None => (None, [].as_slice()),
            };
            verify::run_verify(&src, &xml_out, query_path, verifyta_path, extra_args)?;
        }
    }

    Ok(())
}
