//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

mod config;
mod fic;
mod pan2viper;
mod project;
mod qemu;
mod verify;
mod verifyta;

use project::Project;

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
  VERIFYTA        Path to the verifyta binary (falls back to PATH)
  PANCAKE2VIPER   Path to the pancake2viper binary (falls back to PATH;
                  required for projects with .pnk imports)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Build a Microkit image without running it.
    ///
    /// Reads `fire.toml` from PROJECT_DIR and compiles via `fic`
    /// to `build/<name>.img`.
    Build {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Override the output `.img` path
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Build a Microkit image and launch it on QEMU or hardware.
    ///
    /// Reads `fire.toml` from PROJECT_DIR, compiles via `fic`,
    /// then launches on QEMU or hardware as configured.
    Run {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Override the output `.img` path
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Emit a UPPAAL model via `fic --emit=xta` and run `verifyta` on it.
    ///
    /// Reads `fire.toml` from PROJECT_DIR to locate the source directory,
    /// emits `build/<name>.xml` (skipped when already up to date, like
    /// `fire build`'s image), then runs verifyta on the user-authored query
    /// file and pretty-prints per-query PASS/FAIL results. When the project
    /// has any Pancake (`.pnk`) files, the project's combined Pancake
    /// program is first verified against its contracts with pancake2viper —
    /// the model assumes those contracts, so both halves must pass. Pass
    /// `-o` to also save the report as plain text.
    Verify {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Query file to check (defaults to `<src>/<name>.q` next to the sources)
        #[arg(short, long, value_name = "QUERY_FILE")]
        query: Option<PathBuf>,

        /// Save the verification report (plain text) to this file
        #[arg(short, long, value_name = "OUTPUT_FILE")]
        output: Option<PathBuf>,
    },
}

/// Compile the project to a Microkit image; returns the image path.
///
/// Like `cargo`, the build step always runs but is incremental: when the
/// image is already newer than every source file (and `fire.toml`), the
/// rebuild is skipped. The check is mtime-based — coarser than cargo's
/// fingerprints, but safe: any source edit triggers a rebuild.
fn build_image(project: &Project, output: Option<PathBuf>) -> Result<PathBuf> {
    let config = &project.config;
    let img = match output {
        Some(p) => {
            if p.is_absolute() {
                p
            } else {
                std::env::current_dir()?.join(p)
            }
        }
        None => project
            .build_dir
            .join(format!("{}.img", config.project.name)),
    };

    if let Ok(img_mtime) = fs::metadata(&img).and_then(|m| m.modified()) {
        // fire.toml factors in here (unlike verify's own check) since
        // board/profile/toolchain settings change what gets built.
        let mut latest = project.sources.latest_mtime();
        if let Ok(toml_mtime) = fs::metadata(&project.sources.toml).and_then(|m| m.modified()) {
            latest = latest.max(toml_mtime);
        }
        if img_mtime >= latest {
            eprintln!("  \u{2713} image up to date: {}", img.display());
            return Ok(img);
        }
    }

    eprintln!(
        "fire: building {} for {} ({})",
        config.project.name, config.run.target.board, config.run.target.profile
    );
    let fic_bin = fic::find_fic();
    fic::invoke_fic(&fic_bin, &project.sources.src, &img, &config.run.target)?;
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
            let project = Project::load(project_dir)?;
            build_image(&project, output)?;
        }

        Command::Run {
            project_dir,
            output,
        } => {
            let project = Project::load(project_dir)?;
            let img = build_image(&project, output)?;

            match project.config.run.mode.as_str() {
                "qemu" => {
                    eprintln!("fire: launching qemu-system-aarch64");
                    qemu::run_qemu(&project.config.run.args, &img)?;
                }
                "hardware" => {
                    bail!("hardware deployment is not yet implemented");
                }
                other => bail!("unknown run.mode \"{other}\" (expected: qemu, hardware)"),
            }
        }

        Command::Verify {
            project_dir,
            query,
            output,
        } => {
            let project = Project::load(project_dir)?;
            let config = &project.config;

            let xml_out = project
                .build_dir
                .join(format!("{}.xml", config.project.name));

            // Queries are user-authored (application-dependent): -q flag,
            // or the conventional <src>/<name>.q next to the sources.
            let query = match query {
                Some(q) => q,
                None => {
                    let conventional = project
                        .sources
                        .src
                        .join(format!("{}.q", config.project.name));
                    if !conventional.exists() {
                        bail!(
                            "no query file found: write {} or pass -q <QUERY_FILE>",
                            conventional.display()
                        );
                    }
                    conventional
                }
            };

            eprintln!("fire: verifying {}", config.project.name);
            let (model_checker_path, model_checker_args, code_verifiers) =
                match config.verify.as_ref() {
                    Some(v) if v.model_checker.mode != "verifyta" => {
                        bail!(
                            "unknown verify.model_checker.mode \"{}\" (expected: verifyta)",
                            v.model_checker.mode
                        )
                    }
                    Some(v) => (
                        v.model_checker.path.as_deref(),
                        v.model_checker.args.as_slice(),
                        v.code_verifier.as_slice(),
                    ),
                    None => (None, [].as_slice(), [].as_slice()),
                };
            verify::run_verify(
                &project.sources,
                &xml_out,
                verify::ModelChecker {
                    path: model_checker_path,
                    args: model_checker_args,
                    query: &query,
                },
                verify::CodeVerifiers::from_sections(code_verifiers),
                output.as_deref(),
            )?;
        }
    }

    Ok(())
}
