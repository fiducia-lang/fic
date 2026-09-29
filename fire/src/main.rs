//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

mod config;
mod fic;
mod pan2viper;
mod qemu;
mod verify;
mod verifyta;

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
    /// imports Pancake (`.pnk`), every PD's Pancake program is first
    /// verified against its contracts with pancake2viper — the model
    /// assumes those contracts, so both halves must pass. Pass `-o` to also
    /// save the report as plain text.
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

fn resolve_project(project_dir: Option<PathBuf>) -> Result<(PathBuf, ProjectConfig)> {
    let project_dir = project_dir.unwrap_or_else(|| PathBuf::from("."));
    let project_dir = project_dir
        .canonicalize()
        .with_context(|| format!("project directory not found: {}", project_dir.display()))?;

    let toml_path = project_dir.join("fire.toml");
    let toml_str = fs::read_to_string(&toml_path)
        .with_context(|| format!("could not read {}", toml_path.display()))?;
    let config: ProjectConfig =
        toml::from_str(&toml_str).with_context(|| format!("invalid {}", toml_path.display()))?;

    Ok((project_dir, config))
}

/// Resolve `project.src` against the project directory and ensure `build/` exists.
fn resolve_src(project_dir: &Path, config: &ProjectConfig) -> Result<(PathBuf, PathBuf)> {
    let src = project_dir.join(&config.project.src);
    let src = src.canonicalize().with_context(|| {
        format!(
            "src directory not found: {} (from project.src = {:?})",
            src.display(),
            config.project.src
        )
    })?;

    let build_dir = src.join("build");
    if !build_dir.exists() {
        fs::create_dir_all(&build_dir)
            .with_context(|| format!("could not create build dir: {}", build_dir.display()))?;
    }

    Ok((src, build_dir))
}

/// Latest modification time among every file under `dir`, except the
/// `build/` output directory.
pub(crate) fn latest_mtime_under(dir: &Path) -> Result<std::time::SystemTime> {
    fn walk(dir: &Path, latest: &mut std::time::SystemTime) -> Result<()> {
        for entry in
            fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == "build") {
                    continue;
                }
                walk(&path, latest)?;
            } else if let Ok(mtime) = entry.metadata().and_then(|m| m.modified()) {
                *latest = (*latest).max(mtime);
            }
        }
        Ok(())
    }

    let mut latest = std::time::SystemTime::UNIX_EPOCH;
    walk(dir, &mut latest)?;
    Ok(latest)
}

/// Latest modification time among the project sources (`latest_mtime_under`)
/// plus `fire.toml` itself (board/profile changes must trigger a rebuild).
fn latest_source_mtime(project_dir: &Path, src: &Path) -> Result<std::time::SystemTime> {
    let mut latest = latest_mtime_under(src)?;
    if let Ok(mtime) = fs::metadata(project_dir.join("fire.toml")).and_then(|m| m.modified()) {
        latest = latest.max(mtime);
    }
    Ok(latest)
}

/// Compile the project to a Microkit image; returns the image path.
///
/// Like `cargo`, the build step always runs but is incremental: when the
/// image is already newer than every source file (and `fire.toml`), the
/// rebuild is skipped. The check is mtime-based — coarser than cargo's
/// fingerprints, but safe: any source edit triggers a rebuild.
fn build_image(
    config: &ProjectConfig,
    project_dir: &Path,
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
        None => build_dir.join(format!("{}.img", config.project.name)),
    };

    if let Ok(img_mtime) = fs::metadata(&img).and_then(|m| m.modified()) {
        if img_mtime >= latest_source_mtime(project_dir, src)? {
            eprintln!("  \u{2713} image up to date: {}", img.display());
            return Ok(img);
        }
    }

    eprintln!(
        "fire: building {} for {} ({})",
        config.project.name, config.run.target.board, config.run.target.profile
    );
    let fic_bin = fic::find_fic();
    fic::invoke_fic(&fic_bin, src, &img, &config.run.target)?;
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
            let (project_dir, config) = resolve_project(project_dir)?;
            let (src, build_dir) = resolve_src(&project_dir, &config)?;
            build_image(&config, &project_dir, &src, &build_dir, output)?;
        }

        Command::Run {
            project_dir,
            output,
        } => {
            let (project_dir, config) = resolve_project(project_dir)?;
            let (src, build_dir) = resolve_src(&project_dir, &config)?;
            let img = build_image(&config, &project_dir, &src, &build_dir, output)?;

            match config.run.mode.as_str() {
                "qemu" => {
                    eprintln!("fire: launching qemu-system-aarch64");
                    qemu::run_qemu(&config.run.args, &img)?;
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
            let (project_dir, config) = resolve_project(project_dir)?;
            let (src, build_dir) = resolve_src(&project_dir, &config)?;

            let xml_out = build_dir.join(format!("{}.xml", config.project.name));

            // Queries are user-authored (application-dependent): -q flag,
            // or the conventional <src>/<name>.q next to the sources.
            let query = match query {
                Some(q) => q,
                None => {
                    let conventional = src.join(format!("{}.q", config.project.name));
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
            let pancake_verifier =
                code_verifiers
                    .iter()
                    .find(|c| c.language == "pancake")
                    .map(|c| verify::CodeVerifier {
                        path: c.path.as_deref(),
                        args: c.args.as_slice(),
                    });
            verify::run_verify(
                &src,
                &xml_out,
                verify::ModelChecker {
                    path: model_checker_path,
                    args: model_checker_args,
                    query: &query,
                },
                verify::CodeVerifiers {
                    pancake: pancake_verifier,
                },
                output.as_deref(),
            )?;
        }
    }

    Ok(())
}
