//! `fire` — build, run, and verify Fiducia projects.

use std::fs;
use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};

mod config;
mod external;
mod fic;
mod framac;
mod pan2viper;
mod project;
mod qemu;
mod ring;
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
  verify  Prove the imported code's contracts, then run verifyta on the
          model `fire build` wrote
  clean   Remove a project's generated files

Environment variables (build, run):
  FIRE_FIC        The `fic` binary (falls back to fic beside fire, then PATH)
  MICROKIT_SDK    Path to the Microkit SDK (required by fic)
  GCC             AArch64 cross-compiler binary (required by fic)
  LD              AArch64 cross-linker binary (required by fic)
  CAKE_ML         The CakeML compiler (required for .pnk imports)
  FRAMAC          The frama-c binary (falls back to PATH; reads ACSL contracts)

Environment variables (verify):
  VERIFYTA        Path to the verifyta binary (falls back to PATH)
  FRAMAC          Path to the frama-c binary (falls back to PATH;
                  required for C imports with ACSL contracts)
  PANCAKE2VIPER   Path to the pancake2viper binary (falls back to PATH;
                  required for .pnk imports with contracts)")]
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
    /// `fire verify` then reuses. `--target` picks which; `--pretty` also
    /// writes the model pretty-printed as `build/<name>.xml`, for the UPPAAL GUI.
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

        /// With the `xta` target: also write the model pretty-printed as the XML
        /// the UPPAAL GUI opens, `build/<name>.xml`
        #[arg(long)]
        pretty: bool,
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

    /// Run `verifyta` on the UPPAAL model `fire build` wrote.
    ///
    /// Reads `fire.toml` from `PROJECT_DIR` to locate the source directory,
    /// reads the model `fire build` wrote, `build/<name>.xta` (it neither emits nor
    /// rewrites it: run `fire build` first), then runs
    /// verifyta on every query file in `<src>/spec/` (or the one passed with
    /// `-q`) and pretty-prints per-query PASS/FAIL results. The model assumes
    /// the imported code's contracts, so they are proved first: ACSL in C
    /// with Frama-C, Pancake's with pancake2viper. Both halves must pass. Pass
    /// `-o` to also save the report as plain text.
    Verify {
        /// Directory containing `fire.toml` (defaults to current directory)
        project_dir: Option<PathBuf>,

        /// Query file to check (defaults to every `.q` in `<src>/spec/`)
        #[arg(short, long, value_name = "QUERY_FILE")]
        query: Option<PathBuf>,

        /// Save the verification report (plain text) to this file
        #[arg(short, long, value_name = "OUTPUT_FILE")]
        output: Option<PathBuf>,
    },

    /// Remove a project's generated files.
    ///
    /// Removes `build/` (the image, the model, and anything the UPPAAL GUI
    /// saved beside it, such as `.ugi` files) and `include/gen/`, then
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
    fic::invoke_fic(
        &fic_bin,
        &project.sources.src,
        &project.sources.include,
        &img,
        &config.run.target,
    )?;
    eprintln!("  \u{2713} image: {}", img.display());
    Ok(img)
}

/// The model `fire verify` reads and, with `pretty`, the GUI's pretty-printed
/// XML beside it; each skipped when newer than every source.
fn build_models(project: &Project, pretty: bool) -> Result<()> {
    let model = project.model();
    if verify::build_model(&project.sources, &model, false)? {
        eprintln!("  \u{2713} model up to date: {}", model.display());
    }
    if pretty {
        let pretty_path = project.pretty_model();
        if verify::build_model(&project.sources, &pretty_path, true)? {
            eprintln!(
                "  \u{2713} pretty-printed model up to date: {}",
                pretty_path.display()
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
            pretty,
        } => {
            if output.is_some() && !target.contains(&Target::Img) {
                bail!("-o names the image, but --target does not include img");
            }
            if pretty && !target.contains(&Target::Xta) {
                bail!("--pretty pretty-prints the model, but --target does not include xta");
            }
            let project = Project::load(project_dir)?;
            project.create_build_dir()?;
            if target.contains(&Target::Img) {
                build_image(&project, output)?;
            }
            if target.contains(&Target::Xta) {
                build_models(&project, pretty)?;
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
            let config = &project.config;

            let model = project.model();

            let queries = match query {
                Some(q) => vec![q],
                None => project.queries()?,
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
                &config.project.name,
                &project.sources,
                &model,
                verify::ModelChecker {
                    path: model_checker_path,
                    args: model_checker_args,
                    queries: &queries,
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
