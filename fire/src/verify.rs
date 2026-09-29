//! `fire verify`: prove any Pancake contracts with `pancake2viper`, then
//! check the model (which assumes those contracts) with `verifyta`. Code
//! first, since the model is only worth checking once what it assumes holds.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::config::CodeVerifierSection;
use crate::fic::{find_fic, invoke_fic_xta};
use crate::framac::{annotated_sources, FramaC};
use crate::pan2viper::{pancake_source, Pan2Viper};
use crate::project::Sources;

pub use crate::verifyta::ModelChecker;

/// One `[[verify.code_verifier]]` entry's settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct CodeVerifier<'a> {
    pub path: Option<&'a str>,
    pub args: &'a [String],
}

/// The configured code verifiers, by the foreign-file extension they verify.
#[derive(Debug, Default)]
pub struct CodeVerifiers<'a> {
    pub by_ext: HashMap<&'a str, CodeVerifier<'a>>,
}

/// The verifier language a foreign extension belongs to: `fire.toml` names
/// the language, so `language = "c"` covers both `.c` and `.h`.
pub fn verifier_language(ext: &str) -> &str {
    match ext {
        "h" => "c",
        other => other,
    }
}

impl<'a> CodeVerifiers<'a> {
    pub fn from_sections(sources: &'a Sources, sections: &'a [CodeVerifierSection]) -> Self {
        let by_ext = sources
            .foreign
            .keys()
            .filter_map(|ext| {
                let section = sections
                    .iter()
                    .find(|c| c.language == verifier_language(ext))?;
                Some((
                    ext.as_str(),
                    CodeVerifier {
                        path: section.path.as_deref(),
                        args: section.args.as_slice(),
                    },
                ))
            })
            .collect();
        CodeVerifiers { by_ext }
    }
}

pub(crate) trait Verifier {
    fn path(&self) -> Option<&str>;
    fn env_var(&self) -> &'static str;
    fn bin_name(&self) -> &'static str;
    fn not_found_hint(&self) -> String;

    /// `None` by default: a code verifier's spec lives per-input instead.
    fn spec(&self) -> Option<&Path> {
        None
    }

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
}

pub(crate) const GREEN: &str = "\x1b[32m";
pub(crate) const RED: &str = "\x1b[31m";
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
    let (badge, colour) = if r.passed() {
        ("PASS", GREEN)
    } else {
        ("FAIL", RED)
    };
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
pub fn build_model(sources: &Sources, xml_out: &Path) -> Result<bool> {
    let up_to_date = std::fs::metadata(xml_out)
        .and_then(|m| m.modified())
        .is_ok_and(|xml_mtime| xml_mtime >= sources.latest_mtime());
    if !up_to_date {
        invoke_fic_xta(&find_fic(), &sources.src, xml_out)?;
    }
    Ok(up_to_date)
}

/// `report_out`, if given, is written even when the run itself fails.
pub fn run_verify(
    demo: &str,
    sources: &Sources,
    xml_out: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: &CodeVerifiers<'_>,
    report_out: Option<&Path>,
) -> Result<()> {
    let mut report = Report {
        demo: demo.to_string(),
        ..Report::default()
    };
    let result = run_checks(sources, xml_out, model_checker, code_verifiers, &mut report);

    if let Some(path) = report_out {
        report.write_to(path)?;
    }
    result
}

fn run_checks(
    sources: &Sources,
    xml_out: &Path,
    model_checker: ModelChecker<'_>,
    code_verifiers: &CodeVerifiers<'_>,
    report: &mut Report,
) -> Result<()> {
    let gen_dir = sources.src.join("build/gen");
    for (ext, files) in &sources.foreign {
        // A language whose contracts do not reach the model has nothing to
        // prove; C counts only when it is actually annotated.
        let annotated: Vec<PathBuf> = match ext.as_str() {
            "pnk" => Vec::new(),
            "c" | "h" => annotated_sources(files)?,
            _ => continue,
        };
        if ext != "pnk" && annotated.is_empty() {
            continue;
        }

        let lang = verifier_language(ext);
        let Some(&verifier) = code_verifiers.by_ext.get(ext.as_str()) else {
            report.note(format!(
                "  ✗ no [[verify.code_verifier]] entry (language = \"{lang}\") configured"
            ));
            bail!(
                "this project has contracts in .{ext} files but no code verifier is configured \
                 for them — the UPPAAL model assumes those contracts, so the run cannot be \
                 trusted without it"
            );
        };

        if ext == "pnk" {
            let source = pancake_source(sources, &gen_dir)?.expect("pnk key implies a .pnk file");
            Pan2Viper(verifier).verify(&source, &gen_dir, report)?;
        } else {
            FramaC(verifier).verify(&annotated, report)?;
        }
    }

    model_checker.check(xml_out, report)
}
