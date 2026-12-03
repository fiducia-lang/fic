//! Discover a project's source files once per `fire` invocation.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{bail, Context, Result};

use crate::config::ProjectConfig;

/// Foreign import extensions `Sources` catalogs.
const FOREIGN_EXTENSIONS: &[&str] = &["pnk", "c", "h", "rs"];

/// Where `fic` writes its generated headers: not sources.
const GENERATED: &str = "include/gen";
/// The hand-written system property specifications: the query files.
const SPEC: &str = "spec";

/// Everything `fire` needs to know about one project.
pub struct Project {
    #[allow(dead_code)]
    pub dir: PathBuf,
    pub config: ProjectConfig,
    pub build_dir: PathBuf,
    pub toml: PathBuf,
    #[allow(dead_code)]
    pub fis: PathBuf,
    pub sources: Sources,
}

impl Project {
    pub fn load(project_dir: Option<PathBuf>) -> Result<Self> {
        let named = project_dir.is_some();
        let project_dir = project_dir.unwrap_or_else(|| PathBuf::from("."));
        let project_dir = project_dir
            .canonicalize()
            .with_context(|| format!("project directory not found: {}", project_dir.display()))?;

        let toml_path = project_dir.join("fire.toml");
        if !toml_path.is_file() {
            if named {
                bail!("no fire.toml in {}", project_dir.display());
            }
            bail!(
                "no fire.toml in {}: run fire in a project directory, or pass its path",
                project_dir.display()
            );
        }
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

        let mut sources = Sources::discover(&src)?;
        for dir in &config.project.include {
            let expanded = expand(dir)
                .with_context(|| format!("project.include {dir:?} in {}", toml_path.display()))?;
            sources.include.push(project_dir.join(expanded));
        }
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

    /// Create `build/` if it is not there: the subcommands that write
    /// into it call this, `fire clean` never does.
    pub fn create_build_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.build_dir)
            .with_context(|| format!("could not create build dir: {}", self.build_dir.display()))
    }

    /// Remove what `fire` and `fic` generate: `build/` (and so anything the
    /// UPPAAL GUI saved beside the model) and `include/gen/`, then
    /// `include/` if that leaves it empty. A directory that is not there is
    /// skipped.
    pub fn clean(&self) -> Result<()> {
        let src = &self.sources.src;
        let generated = src.join(GENERATED);
        for dir in [&self.build_dir, &generated] {
            if dir.is_dir() {
                fs::remove_dir_all(dir)
                    .with_context(|| format!("could not remove {}", dir.display()))?;
                eprintln!("  \u{2713} removed {}", dir.display());
            }
        }
        let include = src.join("include");
        if include.is_dir() && fs::read_dir(&include)?.next().is_none() {
            fs::remove_dir(&include)
                .with_context(|| format!("could not remove {}", include.display()))?;
            eprintln!("  \u{2713} removed {}", include.display());
        }
        Ok(())
    }

    /// The query files `fire verify` checks: every `.q` in the project's
    /// `spec/` directory, in name order. They are hand-written, so `clean`
    /// never touches them.
    pub fn queries(&self) -> Result<Vec<PathBuf>> {
        let dir = self.sources.src.join(SPEC);
        let mut found: Vec<PathBuf> = match fs::read_dir(&dir) {
            Ok(entries) => entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "q"))
                .collect(),
            Err(_) => Vec::new(),
        };
        found.sort();
        if found.is_empty() {
            bail!(
                "no query files found: write <name>.q in {} or pass -q <QUERY_FILE>",
                dir.display()
            );
        }
        Ok(found)
    }

    /// The UPPAAL model `fire build` writes and `fire verify` checks: the
    /// textual form verifyta reads.
    pub fn model(&self) -> PathBuf {
        self.build_dir
            .join(format!("{}.xta", self.config.project.name))
    }

    /// The same model pretty-printed as the XML the UPPAAL GUI opens
    /// (`fire build --pretty`).
    pub fn pretty_model(&self) -> PathBuf {
        self.build_dir
            .join(format!("{}.xml", self.config.project.name))
    }
}

/// A project's source files, discovered once.
pub struct Sources {
    pub src: PathBuf,
    #[allow(dead_code)]
    pub fis: Option<PathBuf>,
    #[allow(dead_code)]
    pub fi_files: Vec<PathBuf>,
    pub foreign: HashMap<String, Vec<PathBuf>>,
    pub all_files: Vec<PathBuf>,
    /// `project.include`, resolved: passed to fic as `-I`, and to Frama-C.
    pub include: Vec<PathBuf>,
}

impl Sources {
    pub fn discover(src: &Path) -> Result<Self> {
        let mut sources = Sources {
            src: src.to_path_buf(),
            fis: None,
            fi_files: Vec::new(),
            foreign: HashMap::new(),
            all_files: Vec::new(),
            include: Vec::new(),
        };

        let generated = src.join(GENERATED);
        let mut dirs = vec![src.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in
                fs::read_dir(&dir).with_context(|| format!("failed to read {}", dir.display()))?
            {
                let entry = entry?;
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().is_some_and(|n| n == "build") || path == generated {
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

    pub fn latest_mtime(&self) -> SystemTime {
        self.all_files
            .iter()
            .filter_map(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
            .max()
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

/// `text` with each `$NAME` and `${NAME}` replaced by that environment
/// variable.
fn expand(text: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (name, next) = if let Some(braced) = after.strip_prefix('{') {
            let end = braced
                .find('}')
                .with_context(|| format!("unclosed ${{ in {text:?}"))?;
            (&braced[..end], &braced[end + 1..])
        } else {
            let end = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        if name.is_empty() {
            bail!("a `$` names no variable in {text:?}");
        }
        let value = std::env::var(name).with_context(|| format!("${name} is not set"))?;
        out.push_str(&value);
        rest = next;
    }
    out.push_str(rest);
    Ok(out)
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
        std::fs::create_dir_all(dir.join("include/gen")).unwrap();
        std::fs::write(dir.join("include/gen/types.pnk"), "").unwrap();
        std::fs::write(dir.join("include/gen/types.h"), "").unwrap();
        std::fs::write(dir.join("include/mine.h"), "").unwrap();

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
        // include/gen is fic's; the rest of include/ is the user's.
        assert_eq!(
            sources.foreign.get("h"),
            Some(&vec![dir.join("include/mine.h")])
        );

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

    #[test]
    fn include_reads_the_environment() {
        // `HOME` is set wherever the tests run.
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            super::expand("$HOME/include").unwrap(),
            format!("{home}/include")
        );
        assert_eq!(super::expand("${HOME}x").unwrap(), format!("{home}x"));
        assert_eq!(super::expand("plain/dir").unwrap(), "plain/dir");
        let unset = super::expand("$FIRE_TEST_SURELY_UNSET/x").unwrap_err();
        assert!(unset
            .to_string()
            .contains("$FIRE_TEST_SURELY_UNSET is not set"));
        assert!(super::expand("${HOME").is_err());
        assert!(super::expand("a/$/b").is_err());
    }
}
