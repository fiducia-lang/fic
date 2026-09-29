//! Discover a project's source files once per `fire` invocation, so `build`,
//! `run`, and `verify` each query the result instead of independently
//! re-scanning `src`. Pure path resolution — no file's contents are read
//! here; `pan2viper.rs` reads a discovered `.pnk` file's own text only when
//! it actually concatenates it.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{bail, Context, Result};

use crate::config::ProjectConfig;

/// Extensions `fic` reads as foreign imports (Pancake, C, Rust) — `Sources`
/// catalogs every file under `src` with one of these, regardless of which
/// (if any) `.fi` file imports it.
const FOREIGN_EXTENSIONS: &[&str] = &["pnk", "c", "h", "rs"];

/// Everything `fire` needs to know about one project, resolved once per
/// invocation: `resolve_project`/`resolve_src`'s old jobs (parse `fire.toml`,
/// resolve `project.src`, ensure `build/` exists) plus `Sources::discover`,
/// so `build`/`run`/`verify` each start from the same one setup step instead
/// of separately chaining several.
///
/// `toml` lives here rather than on `Sources`: it isn't even part of `src`
/// in general (only `project_dir`, which `src` is resolved against — they
/// coincide in every project today, but aren't the same thing). `fis` is a
/// source file like any other and `sources.fis` is the discovered (possibly
/// absent) fact; `Project.fis` is the validated copy — every real project
/// has exactly one, so `Project::load` errors otherwise, the same way it
/// already validates `src` and `build_dir`.
pub struct Project {
    /// The resolved directory `fire.toml` lives in — kept for completeness
    /// (distinct from `sources.src` in general, though they coincide in
    /// every project today).
    #[allow(dead_code)]
    pub dir: PathBuf,
    pub config: ProjectConfig,
    pub build_dir: PathBuf,
    /// `fire.toml` itself.
    pub toml: PathBuf,
    /// The project's `.fis` file.
    #[allow(dead_code)]
    pub fis: PathBuf,
    pub sources: Sources,
}

impl Project {
    /// Resolve `project_dir` (defaults to the current directory), read and
    /// parse `fire.toml`, resolve `project.src` against it, ensure `build/`
    /// exists, and discover its sources.
    pub fn load(project_dir: Option<PathBuf>) -> Result<Self> {
        let project_dir = project_dir.unwrap_or_else(|| PathBuf::from("."));
        let project_dir = project_dir
            .canonicalize()
            .with_context(|| format!("project directory not found: {}", project_dir.display()))?;

        let toml_path = project_dir.join("fire.toml");
        let toml_str = fs::read_to_string(&toml_path)
            .with_context(|| format!("could not read {}", toml_path.display()))?;
        let config: ProjectConfig = toml::from_str(&toml_str)
            .with_context(|| format!("invalid {}", toml_path.display()))?;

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

        let sources = Sources::discover(&src)?;
        let fis = sources
            .fis
            .clone()
            .with_context(|| format!("no .fis file found in {}", src.display()))?;

        Ok(Project {
            dir: project_dir,
            config,
            build_dir,
            toml: toml_path,
            fis,
            sources,
        })
    }
}

/// A project's source files, discovered once. A neutral catalog of whatever
/// `src` contains — unlike `Project`, it makes no claim about what a
/// well-formed project must have.
pub struct Sources {
    pub src: PathBuf,
    /// The project's `.fis` file, if `src` has one — `Sources` itself makes
    /// no claim that one exists (`Project.fis` is the validated version), but
    /// `discover` does still reject *more than one*, matching `fic`'s own
    /// `discover_files` (`src/main.rs`): a `.fis` file's name is arbitrary
    /// (no relation to `[project] name`), found only by scanning for the
    /// extension, so silently keeping "whichever the walk saw last" would
    /// hide a real project error instead of reporting it.
    #[allow(dead_code)]
    pub fis: Option<PathBuf>,
    /// Every `.fi` file (one per PD), in file-name order. No current caller
    /// reads this — kept for completeness, since it's part of the same
    /// directory listing that finds `fis` and costs nothing extra to record.
    #[allow(dead_code)]
    pub fi_files: Vec<PathBuf>,
    /// Every foreign source file under `src` (recursively), keyed by
    /// extension. A directory-wide catalog, not tied to which `.fi` (if any)
    /// imports it: e.g. `pan2viper::write_pancake_programs` concatenates
    /// every discovered `.pnk` file together as one program, regardless of
    /// which PD(s) import it.
    pub foreign: HashMap<String, Vec<PathBuf>>,
    /// Every file under `src`, recursively, except `build/` — for the
    /// mtime-based incremental checks `build`/`verify` each do.
    pub all_files: Vec<PathBuf>,
}

impl Sources {
    /// Scan `src` (and every subdirectory except `build/`) in one pass,
    /// classifying each file as it's visited: `.fis`, `.fi`, a foreign
    /// extension (`pnk`/`c`/`h`/`rs`), or just counted for `latest_mtime`. An
    /// explicit stack instead of recursion, so this is the one function, not
    /// a public entry point plus a separate recursive helper.
    pub fn discover(src: &Path) -> Result<Self> {
        let mut sources = Sources {
            src: src.to_path_buf(),
            fis: None,
            fi_files: Vec::new(),
            foreign: HashMap::new(),
            all_files: Vec::new(),
        };

        let mut dirs = vec![src.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in
                fs::read_dir(&dir).with_context(|| format!("failed to read {}", dir.display()))?
            {
                let entry = entry?;
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n == "build") {
                        continue;
                    }
                    dirs.push(path);
                    continue;
                }

                match path.extension().and_then(|e| e.to_str()) {
                    Some("fis") => {
                        if let Some(existing) = &sources.fis {
                            bail!(
                                "multiple .fis files found: {} and {}",
                                existing.display(),
                                path.display()
                            );
                        }
                        sources.fis = Some(path.clone());
                    }
                    Some("fi") => sources.fi_files.push(path.clone()),
                    Some(ext) if FOREIGN_EXTENSIONS.contains(&ext) => {
                        sources
                            .foreign
                            .entry(ext.to_string())
                            .or_default()
                            .push(path.clone());
                    }
                    _ => {}
                }
                sources.all_files.push(path);
            }
        }

        Ok(sources)
    }

    /// Latest modification time among every discovered file.
    pub fn latest_mtime(&self) -> SystemTime {
        self.all_files
            .iter()
            .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .max()
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_foreign_files_by_extension_and_ignores_others() {
        let dir = std::env::temp_dir().join(format!("fire-project-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("proj.fis"), "").unwrap();
        std::fs::write(dir.join("ping.fi"), "").unwrap();
        std::fs::write(dir.join("pong.fi"), "").unwrap();
        std::fs::write(dir.join("device.pnk"), "").unwrap();
        std::fs::write(dir.join("util.c"), "").unwrap();
        std::fs::write(dir.join("README.md"), "").unwrap();

        let sources = Sources::discover(&dir).unwrap();
        assert_eq!(sources.fis, Some(dir.join("proj.fis")));
        let mut fi_files = sources.fi_files.clone();
        fi_files.sort();
        assert_eq!(fi_files, vec![dir.join("ping.fi"), dir.join("pong.fi")]);
        assert_eq!(
            sources.foreign.get("pnk"),
            Some(&vec![dir.join("device.pnk")])
        );
        assert_eq!(sources.foreign.get("c"), Some(&vec![dir.join("util.c")]));
        assert_eq!(sources.foreign.get("md"), None);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_fis_file_is_none_not_an_error() {
        let dir =
            std::env::temp_dir().join(format!("fire-project-test-nofis-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ping.fi"), "").unwrap();

        let sources = Sources::discover(&dir).unwrap();
        assert_eq!(sources.fis, None);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn errors_on_multiple_fis_files() {
        let dir =
            std::env::temp_dir().join(format!("fire-project-test-multifis-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.fis"), "").unwrap();
        std::fs::write(dir.join("b.fis"), "").unwrap();

        assert!(Sources::discover(&dir).is_err());

        std::fs::remove_dir_all(&dir).ok();
    }
}
