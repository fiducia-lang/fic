//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::{Path, PathBuf};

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
  build   Build a Microkit image
  run     Build a Microkit image and launch it on QEMU or hardware
  verify  Emit a UPPAAL model and run verifyta on it

Environment variables (build, run):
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
    /// Build a Microkit image without running it.
    ///
    /// Reads `project.toml` from PROJECT_DIR and compiles via `fic --emit=img`
    /// to `build/<name>.img`.
    Build {
        /// Directory containing `project.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Override the output `.img` path
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Build a Microkit image and launch it on QEMU or hardware.
    ///
    /// Reads `project.toml` from PROJECT_DIR, compiles via `fic --emit=img`,
    /// then launches on QEMU or hardware as configured.
    Run {
        /// Directory containing `project.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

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

        /// Override the query file (takes precedence over `[verify] query`;
        /// defaults to the companion `.q` emitted by fic)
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

/// Resolve `project.src` against the project directory and ensure `build/` exists.
fn resolve_src(project_dir: &Path, cfg: &ProjectConfig) -> Result<(PathBuf, PathBuf)> {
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
        fs::create_dir_all(&build_dir)
            .with_context(|| format!("could not create build dir: {}", build_dir.display()))?;
    }

    Ok((src, build_dir))
}

/// Compile the project to a Microkit image; returns the image path.
fn build_image(
    cfg: &ProjectConfig,
    src: &Path,
    build_dir: &Path,
    output: Option<PathBuf>,
) -> Result<PathBuf> {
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
        src,
        &cfg.run.target.board,
        &cfg.run.target.profile,
        &img,
        cfg.run.target.sdk.as_deref(),
        cfg.run.target.gcc.as_deref(),
        cfg.run.target.ld.as_deref(),
    )?;
    eprintln!("  \u{2713} image: {}", img.display());
    Ok(img)
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Build {
            project_dir,
            output,
        } => {
            let (project_dir, cfg) = resolve_project(project_dir)?;
            let (src, build_dir) = resolve_src(&project_dir, &cfg)?;
            build_image(&cfg, &src, &build_dir, output)?;
        }

        Command::Run {
            project_dir,
            output,
        } => {
            let (project_dir, cfg) = resolve_project(project_dir)?;
            let (src, build_dir) = resolve_src(&project_dir, &cfg)?;
            let img = build_image(&cfg, &src, &build_dir, output)?;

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
            let (src, build_dir) = resolve_src(&project_dir, &cfg)?;

            let xml_out = build_dir.join(format!("{}.xml", cfg.project.name));

            // Query resolution: -q flag > [verify] query (relative to
            // project.toml) > companion .q emitted alongside the model.
            let toml_query = cfg
                .verify
                .as_ref()
                .and_then(|v| v.query.as_ref())
                .map(|q| project_dir.join(q));
            let query_path = query.or(toml_query);

            eprintln!("fire: verifying {}", cfg.project.name);
            let (verifyta_path, extra_args) = match cfg.verify.as_ref() {
                Some(v) if v.mode != "verifyta" => {
                    bail!("unknown verify.mode \"{}\" (expected: verifyta)", v.mode)
                }
                Some(v) => (v.path.as_deref(), v.args.as_slice()),
                None => (None, [].as_slice()),
            };
            verify::run_verify(
                &src,
                &xml_out,
                query_path.as_deref(),
                verifyta_path,
                extra_args,
            )?;
        }
    }

    Ok(())
}
