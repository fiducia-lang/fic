//! `fire verify`: prove the project's contracts — Pancake's with
//! `pancake2viper`, C's with Frama-C — then check the model (which assumes
//! those contracts) with `verifyta`. Code first, since the model is only
//! worth checking once what it assumes holds.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::config::CodeVerifierSection;
use crate::fic::{find_fic, invoke_fic_xta};
use crate::framac::FramaC;
use crate::pan2viper::{pancake_source, Pan2Viper};
use crate::project::Sources;
use crate::ring;

pub use crate::verifyta::ModelChecker;

/// One `[[verify.code_verifier]]` entry's settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodeVerifier<'a> {
    pub path: Option<&'a str>,
    pub args: &'a [String],
    /// The functions whose contracts are assumed, not proved.
    pub assume: &'a [String],
}

/// A foreign language whose contracts reach the model, and so has a code
/// verifier. The one place a file extension is interpreted: everything
/// after this asks the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    /// `.pnk`, proved by `pancake2viper`.
    Pancake,
    /// `.c` and `.h`, proved by Frama-C.
    C,
}

impl Language {
    /// Every language, in the order `fire verify` runs them.
    pub const ALL: [Language; 2] = [Language::Pancake, Language::C];

    /// The language a foreign file's extension belongs to; `None` for one no
    /// verifier covers (`.rs`).
    pub fn of_ext(ext: &str) -> Option<Self> {
        match ext {
            "pnk" => Some(Language::Pancake),
            "c" | "h" => Some(Language::C),
            _ => None,
        }
    }

    /// The `language = "…"` name a `[[verify.code_verifier]]` entry uses.
    pub fn config_name(self) -> &'static str {
        match self {
            Language::Pancake => "pnk",
            Language::C => "c",
        }
    }

    /// The markers that open a contract annotation; a file with none has no
    /// contract to prove.
    fn annotation_markers(self) -> &'static [&'static str] {
        match self {
            Language::Pancake => &["/@"],
            Language::C => &["/*@", "//@"],
        }
    }

    /// The project's files in this language, in discovery order.
    fn files(self, sources: &Sources) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = sources
            .foreign
            .iter()
            .filter(|(ext, _)| Language::of_ext(ext) == Some(self))
            .flat_map(|(_, files)| files.iter().cloned())
            .collect();
        files.sort();
        files
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Language::Pancake => "Pancake",
            Language::C => "C",
        })
    }
}

/// The files among `files` that carry a contract annotation of `lang`.
pub fn annotated_sources(files: &[PathBuf], lang: Language) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for file in files {
        let source = fs::read_to_string(file)
            .with_context(|| format!("failed to read {lang} source {}", file.display()))?;
        if lang
            .annotation_markers()
            .iter()
            .any(|marker| source.contains(marker))
        {
            out.push(file.clone());
        }
    }
    Ok(out)
}

/// The C files WP runs on: an annotated `.c` itself, and an annotated header
/// through the project's `.c` of the same name, which includes it, so the
/// contracts are proved of the bodies and not of a bodiless declaration.
///
/// # Errors
///
/// An annotated header with no such source: its contracts would go
/// unproved.
pub fn proved_on(annotated: &[PathBuf], files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = Vec::new();
    for file in annotated {
        let proved = if file.extension().is_some_and(|e| e == "h") {
            files
                .iter()
                .find(|c| {
                    c.extension().is_some_and(|e| e == "c") && c.file_stem() == file.file_stem()
                })
                .with_context(|| {
                    format!(
                        "{} has contracts but the project has no {}.c to prove them on",
                        file.display(),
                        file.file_stem().unwrap_or_default().to_string_lossy()
                    )
                })?
                .clone()
        } else {
            file.clone()
        };
        if !out.contains(&proved) {
            out.push(proved);
        }
    }
    Ok(out)
}

/// The configured code verifiers, by language.
#[derive(Debug, Default)]
pub struct CodeVerifiers<'a> {
    pub by_lang: HashMap<Language, CodeVerifier<'a>>,
}

impl<'a> CodeVerifiers<'a> {
    pub fn from_sections(sources: &'a Sources, sections: &'a [CodeVerifierSection]) -> Self {
        let by_lang = sources
            .foreign
            .keys()
            .filter_map(|ext| Language::of_ext(ext))
            .filter_map(|lang| {
                let section = sections.iter().find(|c| c.language == lang.config_name())?;
                Some((
                    lang,
                    CodeVerifier {
                        path: section.path.as_deref(),
                        args: section.args.as_slice(),
                        assume: section.assume.as_slice(),
                    },
                ))
            })
            .collect();
        CodeVerifiers { by_lang }
    }
}

pub(crate) trait Verifier {
    fn path(&self) -> Option<&str>;
    fn env_var(&self) -> &'static str;
    fn bin_name(&self) -> &'static str;
    fn not_found_hint(&self) -> String;

    fn find(&self) -> Result<PathBuf> {
        if let Some(p) = self.path() {
            return Ok(PathBuf::from(p));
        }
        if let Ok(path) = std::env::var(self.env_var()) {
            let p = PathBuf::from(path);
            if p.exists() {
                return Ok(p);
            }
        }
        which::which(self.bin_name()).context(self.not_found_hint())
    }
}

pub(crate) trait CheckResult {
    fn label(&self) -> String;
    fn passed(&self) -> bool;
    fn detail(&self) -> Vec<String>;
    /// The row's verdict and its colour: `PASS` or `FAIL`, unless the row
    /// reports something that was neither.
    fn badge(&self) -> (&'static str, &'static str) {
        if self.passed() {
            ("PASS", GREEN)
        } else {
            ("FAIL", RED)
        }
    }
}

pub(crate) const GREEN: &str = "\x1b[32m";
pub(crate) const RED: &str = "\x1b[31m";
pub(crate) const YELLOW: &str = "\x1b[33m";
pub(crate) const RESET: &str = "\x1b[0m";
pub(crate) const DIM: &str = "\x1b[2m";

#[derive(Default)]
pub(crate) struct Report {
    demo: String,
    lines: Vec<String>,
}

impl Report {
    /// A `verify <part>  demo: <name>  key: value …` line, to the report file
    /// only — the format `benchmark.yml` reads its verification table from.
    pub(crate) fn stat(&mut self, part: &str, fields: &str) {
        self.lines
            .push(format!("verify {part:<10} demo: {}  {fields}", self.demo));
    }

    pub(crate) fn note(&mut self, msg: impl std::fmt::Display) {
        eprintln!("{msg}");
        self.lines.push(msg.to_string());
    }

    fn write_to(&self, path: &Path) -> Result<()> {
        std::fs::write(path, format!("{}\n", self.lines.join("\n")))
            .with_context(|| format!("failed to write {}", path.display()))
    }
}

pub(crate) fn print_row(r: &impl CheckResult, report: &mut Report) {
    let width = 55usize;
    let label = r.label();
    let padding = width.saturating_sub(label.len());
    let (badge, colour) = r.badge();
    eprintln!("  {label}{:padding$}  {colour}{badge}{RESET}", "");
    report
        .lines
        .push(format!("  {label}{:padding$}  {badge}", ""));
    for line in r.detail() {
        eprintln!("  {DIM}{line}{RESET}");
        report.lines.push(format!("  {line}"));
    }
}

/// Writes the model unless it is newer than every source; true if it was.
/// `pretty` asks for the GUI's pretty-printed XML instead of the text.
pub fn build_model(sources: &Sources, model: &Path, pretty: bool) -> Result<bool> {
    let up_to_date = std::fs::metadata(model)
        .and_then(|m| m.modified())
        .is_ok_and(|model_mtime| model_mtime >= sources.latest_mtime());
    if !up_to_date {
        invoke_fic_xta(&find_fic(), &sources.src, &sources.include, model, pretty)?;
    }
    Ok(up_to_date)
}

/// `report_out`, if given, is written even when the run itself fails.
pub fn run_verify(
    demo: &str,
    sources: &Sources,
    model: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: &CodeVerifiers<'_>,
    report_out: Option<&Path>,
) -> Result<()> {
    let mut report = Report {
        demo: demo.to_string(),
        ..Report::default()
    };
    let result = run_checks(sources, model, model_checker, code_verifiers, &mut report);

    if let Some(path) = report_out {
        report.write_to(path)?;
    }
    result
}

fn run_checks(
    sources: &Sources,
    model: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: &CodeVerifiers<'_>,
    report: &mut Report,
) -> Result<()> {
    let include = sources.src.join("include");
    let gen_dir = sources.src.join("build/gen");
    for lang in Language::ALL {
        let files = lang.files(sources);
        if files.is_empty() {
            continue;
        }
        // A file with no annotation has no contract, so nothing reaches the
        // model and nothing needs proving — whatever the language.
        let annotated = annotated_sources(&files, lang)?;
        if annotated.is_empty() {
            report.note(format!(
                "  ✓ no contracts in the project's {lang} files; nothing to prove"
            ));
            continue;
        }

        let Some(&verifier) = code_verifiers.by_lang.get(&lang) else {
            let name = lang.config_name();
            report.note(format!(
                "  ✗ no [[verify.code_verifier]] entry (language = \"{name}\") configured"
            ));
            bail!(
                "this project has {lang} contracts but no code verifier is configured for \
                 them — the UPPAAL model assumes those contracts, so the run cannot be \
                 trusted without it"
            );
        };

        match lang {
            // pancake2viper takes the whole program, annotated files or not:
            // an annotated export may call into an unannotated file.
            Language::Pancake => {
                if !verifier.assume.is_empty() {
                    bail!(
                        "`assume` is not supported for language = \"pnk\": pancake2viper \
                         proves the whole program"
                    );
                }
                // A ring file is proved apart, against fic's model.
                let ring = ring::find(&sources.src, &include)?;
                if let Some(ring) = &ring {
                    Pan2Viper(verifier).verify_ring(ring, &include, &gen_dir, report)?;
                    ring::print_assumed(report);
                }
                let file = ring.as_ref().map(|r| r.file.as_path());
                if let Some(source) = pancake_source(sources, &include, file)? {
                    Pan2Viper(verifier).verify(&source, &include, &gen_dir, report)?;
                }
            }
            Language::C => {
                let proved = proved_on(&annotated, &files)?;
                FramaC(verifier).verify(&proved, &sources.src, &include, report)?;
            }
        }
    }

    model_checker.check(model, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_is_proved_on_its_source() {
        let files = [
            PathBuf::from("p/include/eth.h"),
            PathBuf::from("p/src/eth.c"),
            PathBuf::from("p/src/util.c"),
        ];
        assert_eq!(
            proved_on(&[files[0].clone()], &files).unwrap(),
            [PathBuf::from("p/src/eth.c")]
        );
        assert_eq!(
            proved_on(&[files[0].clone(), files[1].clone()], &files).unwrap(),
            [PathBuf::from("p/src/eth.c")],
            "once"
        );
        let lone = PathBuf::from("p/include/dbg.h");
        let err = proved_on(&[lone], &files).unwrap_err().to_string();
        assert!(
            err.contains("has contracts but the project has no dbg.c"),
            "{err}"
        );
    }

    #[test]
    fn an_extension_names_its_language_once() {
        assert_eq!(Language::of_ext("pnk"), Some(Language::Pancake));
        assert_eq!(Language::of_ext("c"), Some(Language::C));
        assert_eq!(Language::of_ext("h"), Some(Language::C));
        assert_eq!(Language::of_ext("rs"), None);
    }

    #[test]
    fn only_annotated_files_count_in_either_language() {
        let dir = std::env::temp_dir().join("fire-verify-test");
        std::fs::create_dir_all(&dir).unwrap();
        let with_c = dir.join("with.h");
        let without_c = dir.join("without.h");
        let with_pnk = dir.join("with.pnk");
        let without_pnk = dir.join("without.pnk");
        std::fs::write(&with_c, "/*@ assigns \\nothing; */\nint f(void);\n").unwrap();
        std::fs::write(&without_c, "/* plain */\nint g(void);\n").unwrap();
        std::fs::write(
            &with_pnk,
            "export fun 1 f() {\n  /@ ensures retval == 0 @/\n  return 0;\n}\n",
        )
        .unwrap();
        std::fs::write(&without_pnk, "export fun 1 g() { return 0; }\n").unwrap();

        let found = annotated_sources(&[with_c.clone(), without_c], Language::C).unwrap();
        assert_eq!(found, vec![with_c]);
        let found = annotated_sources(&[without_pnk, with_pnk.clone()], Language::Pancake).unwrap();
        assert_eq!(found, vec![with_pnk]);
    }
}
