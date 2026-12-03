//! Prove a project's ACSL with Frama-C, as `pan2viper` proves its Viper.
//!
//! `fic` extracts each C function's contract for the model; nothing in that
//! step checks the contract against the code. Frama-C's WP plugin does, so
//! `fire verify` runs it first — the model assumes what it proves.
//!
//! `verify` sends only the files that carry an annotation (`verify.rs`'s
//! gate): a project's other C is opaque in the model and has nothing to
//! check.
//!
//! A function named in the entry's `assume` is not proved: WP skips it
//! (`-wp-skip-fct`) and its callers use its contract as given. Each file's
//! assumed functions get an `ASSUMED` row, so a run never reads as having
//! proved what it took on trust; a name no file defines is an error, not an
//! assumption. WP takes only names the file defines, so `defines` finds
//! them, by the text of a definition.
//!
//! A contract on a function that none of the files defines is reported by
//! `external.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::external;
use crate::verify::{print_row, CheckResult, CodeVerifier, Report, Verifier, YELLOW};

/// What Frama-C's preprocessor is given for `file`, as `fic` gives it when
/// it reads the contracts: the file's own directory, then `includes` in
/// order. C17, since Frama-C's libc defines `bool` only up to there and
/// GCC 15 preprocesses as C23 by default.
pub(crate) fn cpp_args(file: &Path, includes: &[PathBuf]) -> Vec<String> {
    let own = file.parent().filter(|d| !d.as_os_str().is_empty());
    let mut args: Vec<String> = own
        .into_iter()
        .chain(includes.iter().map(PathBuf::as_path))
        .map(|dir| format!("-cpp-extra-args=-I{}", dir.display()))
        .collect();
    args.push("-cpp-extra-args=-std=c17".to_string());
    args
}

struct FramaCResult {
    file: String,
    ok: bool,
    tail: Vec<String>,
}

impl CheckResult for FramaCResult {
    fn label(&self) -> String {
        format!("ACSL: {}", self.file)
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

/// The functions of a file whose contracts were assumed.
struct Assumed {
    file: String,
    functions: Vec<String>,
}

impl CheckResult for Assumed {
    fn label(&self) -> String {
        let n = self.functions.len();
        format!(
            "ACSL: {}, {n} function{} not proved",
            self.file,
            if n == 1 { "" } else { "s" }
        )
    }

    fn passed(&self) -> bool {
        true
    }

    fn badge(&self) -> (&'static str, &'static str) {
        ("ASSUMED", YELLOW)
    }

    fn detail(&self) -> Vec<String> {
        vec![format!("    {}", self.functions.join(", "))]
    }
}

/// Frama-C's WP plugin, run with a `[[verify.code_verifier]]` entry's settings.
pub(crate) struct FramaC<'a>(pub CodeVerifier<'a>);

impl Verifier for FramaC<'_> {
    fn path(&self) -> Option<&str> {
        self.0.path
    }
    fn env_var(&self) -> &'static str {
        "FRAMAC"
    }
    fn bin_name(&self) -> &'static str {
        "frama-c"
    }
    fn not_found_hint(&self) -> String {
        "frama-c not found, but this project imports annotated C — set `path` in a \
         [[verify.code_verifier]] entry (language = \"c\"), $FRAMAC, or add it to PATH. The \
         UPPAAL model assumes the contracts it proves, so the run cannot be trusted without it"
            .to_string()
    }
}

impl FramaC<'_> {
    /// Run Frama-C's WP plugin over each annotated file, with `includes` on
    /// the include path. A row names its file by its path in the project,
    /// `src`.
    ///
    /// # Errors
    ///
    /// Frama-C missing, or a file whose contracts it cannot prove — in
    /// which case the model's assumptions do not hold of the code and the
    /// run stops before the model checker.
    pub(crate) fn verify(
        &self,
        files: &[PathBuf],
        src: &Path,
        includes: &[PathBuf],
        report: &mut Report,
    ) -> Result<()> {
        let tool = self.find().inspect_err(|_| {
            report.stat(
                "contracts",
                &format!(
                    "result: SKIPPED (frama-c not found)  files: {}",
                    files.len()
                ),
            );
        })?;
        let assumed = self.assumed_by_file(files, src)?;
        report.note(format!("  ✓ Running frama-c: {}", tool.display()));
        report.note("");

        let mut failed = 0usize;
        let mut goals = (0usize, 0usize);
        for (file, assumed) in files.iter().zip(&assumed) {
            let mut cmd = Command::new(&tool);
            if !assumed.is_empty() {
                cmd.arg("-wp-skip-fct").arg(assumed.join(","));
            }
            // `-wp-rte` and the prover are the project's call, through `args`.
            cmd.arg("-wp");
            cmd.args(cpp_args(file, includes));
            cmd.args(self.0.args).arg(file);

            let output = cmd
                .output()
                .with_context(|| format!("failed to run {}", tool.display()))?;
            let ok = output.status.success() && !goals_unproved(&output.stdout);
            if !ok {
                failed += 1;
            }
            let (proved, total) = goals_proved(&output.stdout);
            goals.0 += proved;
            goals.1 += total;
            // A file with every goal assumed away proved nothing: its only
            // row is the assumed one.
            if !ok || total > 0 || assumed.is_empty() {
                print_row(
                    &FramaCResult {
                        file: file_label(file, src),
                        ok,
                        tail: if ok { Vec::new() } else { tail(&output) },
                    },
                    report,
                );
            }
            if !assumed.is_empty() {
                print_row(
                    &Assumed {
                        file: file_label(file, src),
                        functions: assumed.clone(),
                    },
                    report,
                );
            }
        }
        let external = external::report(&tool, files, &assumed, src, includes, report);
        if external.edited {
            failed += 1;
        }
        let assumed = assumed.iter().map(Vec::len).sum::<usize>() + external.assumed;

        // `functions`: the contracts WP was given to prove, from the plugin.
        // `goals`: WP's own count, so a run that proved nothing reads as 0/0.
        report.stat(
            "contracts",
            &format!(
                "result: {}  files: {}{}  goals: {}/{}{}{}",
                if failed == 0 { "PASS" } else { "FAIL" },
                files.len(),
                external
                    .proved
                    .map_or_else(String::new, |n| format!("  functions: {n}")),
                goals.0,
                goals.1,
                if assumed == 0 {
                    String::new()
                } else {
                    format!("  assumed: {assumed}")
                },
                if external.by_fic == 0 {
                    String::new()
                } else {
                    format!("  external: {}", external.by_fic)
                }
            ),
        );

        if failed == 0 {
            Ok(())
        } else {
            bail!(
                "frama-c could not prove the project's ACSL contracts — the UPPAAL model assumes \
                 them, so its result would not hold of the code"
            )
        }
    }
}

impl FramaC<'_> {
    /// The entry's `assume`d functions, by the file among `files` that
    /// defines each.
    ///
    /// # Errors
    ///
    /// A name none of them defines: a misspelt name, or a function of a
    /// file with no contract, which WP is not run on.
    fn assumed_by_file(&self, files: &[PathBuf], src: &Path) -> Result<Vec<Vec<String>>> {
        let sources = files
            .iter()
            .map(|file| {
                fs::read_to_string(file)
                    .with_context(|| format!("failed to read C source {}", file.display()))
            })
            .collect::<Result<Vec<_>>>()?;
        if let Some(name) = self
            .0
            .assume
            .iter()
            .find(|name| !sources.iter().any(|source| defines(source, name)))
        {
            bail!(
                "`assume` names `{name}`, which no C file sent to frama-c defines ({})",
                files
                    .iter()
                    .map(|f| file_label(f, src))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        Ok(sources
            .iter()
            .map(|source| {
                self.0
                    .assume
                    .iter()
                    .filter(|name| defines(source, name))
                    .cloned()
                    .collect()
            })
            .collect())
    }
}

/// Whether `source` defines the C function `name`: the name, a parameter
/// list with no parenthesis inside, then the body's `{`. A call is followed
/// by `;` or sits in an expression, so only a definition matches; one with a
/// function-pointer parameter is missed, and is then reported as undefined.
fn defines(source: &str, name: &str) -> bool {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    source.match_indices(name).any(|(at, _)| {
        if source[..at].chars().next_back().is_some_and(is_ident) {
            return false;
        }
        let Some(params) = source[at + name.len()..].trim_start().strip_prefix('(') else {
            return false;
        };
        let Some(close) = params.find(['(', ')', ';', '{', '}']) else {
            return false;
        };
        params[close..]
            .strip_prefix(')')
            .is_some_and(|rest| rest.trim_start().starts_with('{'))
    })
}

/// Frama-C's WP plugin reports unproved goals on stdout and still exits 0,
/// so the summary is what decides, not the status. `Unknown` is a goal the
/// prover could neither prove nor refute (an RTE goal Qed cannot discharge,
/// say), which is unproved all the same.
fn goals_unproved(stdout: &[u8]) -> bool {
    String::from_utf8_lossy(stdout).lines().any(|l| {
        l.contains("Unproved")
            || l.contains("Timeout")
            || l.contains("Failed")
            || l.contains("Unknown")
    })
}

/// WP's summary, `[wp] Proved goals:   a / b`, summed over its occurrences.
fn goals_proved(stdout: &[u8]) -> (usize, usize) {
    let mut proved = 0;
    let mut total = 0;
    for line in String::from_utf8_lossy(stdout).lines() {
        let Some(rest) = line.split("Proved goals:").nth(1) else {
            continue;
        };
        let mut parts = rest.split('/').map(|p| p.trim().parse::<usize>().ok());
        if let (Some(Some(a)), Some(Some(b))) = (parts.next(), parts.next()) {
            proved += a;
            total += b;
        }
    }
    (proved, total)
}

/// `file` as a row names it: its path inside the project, `src/eth.c`.
fn file_label(file: &Path, src: &Path) -> String {
    file.strip_prefix(src).unwrap_or(file).display().to_string()
}

fn tail(output: &std::process::Output) -> Vec<String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    stdout
        .lines()
        .chain(stderr.lines())
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wp_goal_counts_are_summed_from_its_summary_lines() {
        assert_eq!(
            goals_proved(b"[wp] Proved goals:    2 / 3\n[wp] Unproved: tally_ensures\n"),
            (2, 3)
        );
        assert_eq!(
            goals_proved(b"[wp] Proved goals:   1 / 1\n[wp] Proved goals:    3 / 3\n"),
            (4, 4)
        );
        assert_eq!(goals_proved(b"[kernel] Parsing x.c\n"), (0, 0));
    }

    #[test]
    fn the_preprocessor_searches_the_files_directory_then_each_include() {
        let includes = [PathBuf::from("p/include"), PathBuf::from("/vendor/inc")];
        assert_eq!(
            cpp_args(Path::new("p/src/eth.c"), &includes),
            [
                "-cpp-extra-args=-Ip/src",
                "-cpp-extra-args=-Ip/include",
                "-cpp-extra-args=-I/vendor/inc",
                "-cpp-extra-args=-std=c17",
            ]
        );
        // A bare file name has no directory of its own to add.
        assert_eq!(
            cpp_args(Path::new("eth.c"), &[]),
            ["-cpp-extra-args=-std=c17"]
        );
    }

    #[test]
    fn a_row_names_a_file_by_its_path_in_the_project() {
        let src = Path::new("demo/datadiode");
        assert_eq!(
            file_label(Path::new("demo/datadiode/src/eth.c"), src),
            "src/eth.c"
        );
        assert_eq!(file_label(Path::new("demo/datadiode/top.c"), src), "top.c");
        // Outside the project: the path as given.
        assert_eq!(file_label(Path::new("/opt/x.c"), src), "/opt/x.c");
    }

    #[test]
    fn a_definition_is_told_from_a_call_and_a_declaration() {
        let source = "int rx(int *dst);\n\
                      static int scan(void)\n{\n    return 0;\n}\n\
                      int poll(void) {\n    if (!rx(cur)) {\n        return scan();\n    }\n}\n";
        assert!(defines(source, "scan"));
        assert!(defines(source, "poll"));
        // Declared and called, never defined.
        assert!(!defines(source, "rx"));
        // Part of a longer name.
        assert!(!defines(source, "can"));
        assert!(!defines(source, "pol"));
    }

    #[test]
    fn an_unproved_goal_fails_even_on_a_zero_exit() {
        assert!(goals_unproved(
            b"[wp] Proved goals:    2 / 3\n[wp] Unproved: tally_ensures\n"
        ));
        assert!(!goals_unproved(b"[wp] Proved goals:    3 / 3\n"));
        assert!(goals_unproved(
            b"[wp] [Unknown] typed_tally_assert_rte_signed_overflow (Qed)\n[wp] Proved goals:    8 / 9\n  Unknown:         1\n"
        ));
    }
}
