//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};

mod config;
mod fic;
mod framac;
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
  build   Build a Microkit image and its UPPAAL model
  run     Build a Microkit image and launch it on QEMU or hardware
  verify  Emit a UPPAAL model and run verifyta on it
  clean   Remove a project's generated files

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

/// What `fire build --target` builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Target {
    Img,
    Xta,
}

#[derive(Subcommand)]
enum Command {
    /// Build a Microkit image without running it, and the UPPAAL model.
    ///
    /// Reads `fire.toml` from `PROJECT_DIR` and compiles via `fic`
    /// to `build/<name>.img` and `build/<name>.xta`, the model
    /// `fire verify` then reuses. `--target` picks which; `--layout` also
    /// writes the model laid out as `build/<name>.xml`, for the UPPAAL GUI.
    Build {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Override the output `.img` path
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// What to build: `img` (the Microkit boot image), `xta` (the UPPAAL
        /// model), or both, comma-separated
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = [Target::Img, Target::Xta])]
        target: Vec<Target>,

        /// With the `xta` target: also write the model laid out as the XML
        /// the UPPAAL GUI opens, `build/<name>.xml`
        #[arg(long)]
        layout: bool,
    },

    /// Build a Microkit image and launch it on QEMU or hardware.
    ///
    /// Reads `fire.toml` from `PROJECT_DIR`, compiles via `fic`,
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
    /// Reads `fire.toml` from `PROJECT_DIR` to locate the source directory,
    /// emits `build/<name>.xta` (skipped when already up to date, like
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

    /// Remove a project's generated files.
    ///
    /// Removes `build/` (the image, the model, and anything the UPPAAL GUI
    /// saved beside it, such as `.ugi` layouts) and `include/gen/`, then
    /// `include/` if that leaves it empty. Sources are never touched.
    Clean {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,
    },
}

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
        let mut latest = project.sources.latest_mtime();
        if let Ok(toml_mtime) = fs::metadata(&project.toml).and_then(|m| m.modified()) {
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

/// The model `fire verify` reads and, with `layout`, the GUI's laid-out
/// XML beside it; each skipped when newer than every source.
fn build_models(project: &Project, layout: bool) -> Result<()> {
    let model = project.model();
    if verify::build_model(&project.sources, &model, false)? {
        eprintln!("  \u{2713} model up to date: {}", model.display());
    }
    if layout {
        let laid_out = project.laid_out_model();
        if verify::build_model(&project.sources, &laid_out, true)? {
            eprintln!(
                "  \u{2713} laid-out model up to date: {}",
                laid_out.display()
            );
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Build {
            project_dir,
            output,
            target,
            layout,
        } => {
            if output.is_some() && !target.contains(&Target::Img) {
                bail!("-o names the image, but --target does not include img");
            }
            if layout && !target.contains(&Target::Xta) {
                bail!("--layout lays out the model, but --target does not include xta");
            }
            let project = Project::load(project_dir)?;
            project.create_build_dir()?;
            if target.contains(&Target::Img) {
                build_image(&project, output)?;
            }
            if target.contains(&Target::Xta) {
                build_models(&project, layout)?;
            }
        }

        Command::Run {
            project_dir,
            output,
        } => {
            let project = Project::load(project_dir)?;
            project.create_build_dir()?;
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

        Command::Clean { project_dir } => Project::load(project_dir)?.clean()?,

        Command::Verify {
            project_dir,
            query,
            output,
        } => {
            let project = Project::load(project_dir)?;
            project.create_build_dir()?;
            let config = &project.config;

            let model = project.model();

            let query = if let Some(q) = query {
                q
            } else {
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
            };

            eprintln!("fire: verifying {}", config.project.name);
            if verify::build_model(&project.sources, &model, false)? {
                eprintln!("  \u{2713} model up to date: {}", model.display());
            }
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
                &config.project.name,
                &project.sources,
                &model,
                verify::ModelChecker {
                    path: model_checker_path,
                    args: model_checker_args,
                    query: &query,
                },
                &verify::CodeVerifiers::from_sections(&project.sources, code_verifiers),
                output.as_deref(),
            )?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(args: &[&str]) -> Vec<Target> {
        let cli = Cli::try_parse_from([&["fire", "build"], args].concat()).unwrap();
        let Command::Build { target, .. } = cli.command else {
            unreachable!("parsed `fire build`")
        };
        target
    }

    #[test]
    fn build_targets_default_to_both_and_split_on_commas() {
        assert_eq!(targets(&[]), [Target::Img, Target::Xta]);
        assert_eq!(targets(&["--target=xta"]), [Target::Xta]);
        assert_eq!(targets(&["--target=xta,img"]), [Target::Xta, Target::Img]);
        assert!(Cli::try_parse_from(["fire", "build", "--target=elf"]).is_err());
    }
}
