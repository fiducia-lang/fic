//! Project-level compilation: discover files in a directory and build a unified AST.
//!
//! A Fiducia project directory contains exactly one `.fis` file (system description)
//! and zero or more `.fi` files (per-PD implementations). Each `.fi` file is bound
//! to a protection domain by its filename stem (e.g., `eth_outer.fi` -> PD `eth_outer`).

use std::fmt;
use std::fs;
use std::path::Path;

use std::collections::HashMap;

use crate::parser::validate::{self, SourceFile};
use crate::parser::{parse_system, parse_program, PdProgram, Project};

/// Errors that can occur during project parsing.
#[derive(Debug)]
pub enum ProjectError {
    /// A file-level parse error, tagged with filename.
    Parse {
        /// The file that failed to parse.
        filename: String,
        /// The parse errors from that file.
        errors: Vec<crate::parser::ParseError>,
    },
    /// Cross-reference validation errors (already have filenames attached).
    Validation(Vec<crate::parser::ParseError>),
    /// Security type checking errors (information flow violations).
    TypeCheck(Vec<crate::parser::ParseError>),
    /// A project-level structural error (e.g., missing `.fis` file).
    Project(String),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Parse { filename, errors } => {
                for e in errors {
                    writeln!(f, "{}", e.clone().with_filename(filename))?;
                }
                Ok(())
            }
            ProjectError::Validation(errors) | ProjectError::TypeCheck(errors) => {
                for e in errors {
                    writeln!(f, "{e}")?;
                }
                Ok(())
            }
            ProjectError::Project(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ProjectError {}

/// Parse a project directory containing one `.fis` and zero or more `.fi` files.
///
/// Returns a unified [`Project`] AST or a list of errors. The `.fi` files are
/// sorted alphabetically for deterministic output.
pub fn parse_project(dir: &Path) -> Result<Project, Vec<ProjectError>> {
    let entries = fs::read_dir(dir).map_err(|e| {
        vec![ProjectError::Project(format!(
            "failed to read directory {}: {}",
            dir.display(),
            e
        ))]
    })?;

    let mut fis_files = Vec::new();
    let mut fi_files = Vec::new();

    for entry in entries {
        let entry =
            entry.map_err(|e| vec![ProjectError::Project(format!("failed to read entry: {e}"))])?;
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("fis") => fis_files.push(path),
            Some("fi") => fi_files.push(path),
            _ => {}
        }
    }

    // Validate exactly one .fis file
    if fis_files.is_empty() {
        return Err(vec![ProjectError::Project(
            "no .fis file found in project directory".into(),
        )]);
    }
    if fis_files.len() > 1 {
        let names: Vec<_> = fis_files.iter().map(|p| p.display().to_string()).collect();
        return Err(vec![ProjectError::Project(format!(
            "multiple .fis files found: {}",
            names.join(", ")
        ))]);
    }

    let mut errors = Vec::new();

    // Parse the .fis file
    let fis_path = &fis_files[0];
    let fis_content = fs::read_to_string(fis_path).map_err(|e| {
        vec![ProjectError::Project(format!(
            "failed to read {}: {}",
            fis_path.display(),
            e
        ))]
    })?;

    let fis_filename = fis_path.display().to_string();

    let system = match parse_system(&fis_content) {
        Ok(system) => Some(system),
        Err(parse_errors) => {
            errors.push(ProjectError::Parse {
                filename: fis_filename.clone(),
                errors: parse_errors,
            });
            None
        }
    };

    // Parse each .fi file
    fi_files.sort(); // deterministic order
    let (programs, program_sources) = parse_fi_files(&fi_files, &mut errors);

    if !errors.is_empty() {
        return Err(errors);
    }

    let system = system.unwrap();

    // Run cross-reference validation
    let sys_source = SourceFile {
        content: fis_content,
        filename: fis_filename,
    };
    let validation_errors = validate::validate(&system, &sys_source, &program_sources);
    if !validation_errors.is_empty() {
        return Err(vec![ProjectError::Validation(validation_errors)]);
    }

    // Run security type checking (information flow)
    let typecheck_errors = crate::typecheck::typecheck(&system, &sys_source, &program_sources);
    if !typecheck_errors.is_empty() {
        return Err(vec![ProjectError::TypeCheck(typecheck_errors)]);
    }

    Ok(Project { system, programs })
}

fn parse_fi_files(
    fi_files: &[std::path::PathBuf],
    errors: &mut Vec<ProjectError>,
) -> (
    Vec<PdProgram>,
    HashMap<String, (crate::parser::Program, SourceFile)>,
) {
    let mut programs = Vec::new();
    let mut program_sources = HashMap::new();

    for fi_path in fi_files {
        let content = match fs::read_to_string(fi_path) {
            Ok(c) => c,
            Err(e) => {
                errors.push(ProjectError::Project(format!(
                    "failed to read {}: {}",
                    fi_path.display(),
                    e
                )));
                continue;
            }
        };

        let pd_name = fi_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let fi_filename = fi_path.display().to_string();

        match parse_program(&content) {
            Ok(program) => {
                program_sources.insert(
                    pd_name.clone(),
                    (
                        program.clone(),
                        SourceFile {
                            content,
                            filename: fi_filename,
                        },
                    ),
                );
                programs.push(PdProgram { pd_name, program });
            }
            Err(parse_errors) => {
                errors.push(ProjectError::Parse {
                    filename: fi_filename,
                    errors: parse_errors,
                });
            }
        }
    }

    (programs, program_sources)
}
