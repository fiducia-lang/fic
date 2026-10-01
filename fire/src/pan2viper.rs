//! Concatenate the project's `.pnk` files and pipe them to
//! `pancake2viper verify -`, matching its own documented multi-file idiom
//! (`cat foo.pnk bar.pnk | pancake2viper verify -`; its CLI takes exactly
//! one input). It pipes that input through its own `cpp -P -C` with no `-I`
//! flags either way, so a quoted `#include "<project>_types.pnk"` only
//! resolves via cpp's current-directory fallback — hence `current_dir(gen_dir)`
//! below, where `fic` wrote that header.
//!
//! That header is also prepended. pancake2viper reads `/@ method … @/`
//! declarations with a regex over its raw input, before `cpp` runs, so a
//! declaration reached only through `#include` is never seen; the header's
//! include guard keeps the second copy inert.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use crate::config::CodeVerifierSection;
use crate::project::Sources;
use crate::verify::{print_row, CheckResult, Report, Verifier};

pub fn pancake_source(sources: &Sources, gen_dir: &Path) -> Result<Option<String>> {
    let Some(pnk_files) = sources.foreign.get("pnk") else {
        return Ok(None);
    };
    if pnk_files.is_empty() {
        return Ok(None);
    }

    let mut text = String::new();
    let header = sources
        .fis
        .as_deref()
        .and_then(Path::file_stem)
        .map(|stem| gen_dir.join(format!("{}_types.pnk", stem.to_string_lossy())));
    if let Some(header) = header.filter(|h| h.exists()) {
        let decls = fs::read_to_string(&header)
            .with_context(|| format!("failed to read {}", header.display()))?;
        text.push_str(&decls);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    for file in pnk_files {
        let source = fs::read_to_string(file)
            .with_context(|| format!("failed to read Pancake source {}", file.display()))?;
        text.push_str(&source);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    Ok(Some(text))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CodeVerifier<'a> {
    pub path: Option<&'a str>,
    pub args: &'a [String],
}

#[derive(Debug, Default)]
pub struct CodeVerifiers<'a> {
    pub by_ext: HashMap<&'a str, CodeVerifier<'a>>,
}

impl<'a> CodeVerifiers<'a> {
    pub fn from_sections(sources: &'a Sources, sections: &'a [CodeVerifierSection]) -> Self {
        let by_ext = sources
            .foreign
            .keys()
            .filter_map(|ext| {
                let section = sections.iter().find(|c| &c.language == ext)?;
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

impl Verifier for CodeVerifier<'_> {
    fn path(&self) -> Option<&str> {
        self.path
    }
    fn env_var(&self) -> &'static str {
        "PANCAKE2VIPER"
    }
    fn bin_name(&self) -> &'static str {
        "pancake2viper"
    }
    fn not_found_hint(&self) -> String {
        "pancake2viper not found, but this project imports Pancake — set `path` in a \
         [[verify.code_verifier]] entry (language = \"pnk\"), $PANCAKE2VIPER, or add it to \
         PATH. The UPPAAL model assumes the contracts it proves, so the run cannot be trusted \
         without it"
            .to_string()
    }
}

struct PancakeResult {
    ok: bool,
    tail: Vec<String>,
}

impl CheckResult for PancakeResult {
    fn label(&self) -> String {
        "Pancake".to_string()
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

impl CodeVerifier<'_> {
    pub(crate) fn verify_pancake(
        &self,
        source: &str,
        gen_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let names = exports(source);
        let tool = self.find().inspect_err(|_| {
            report.stat(
                "contracts",
                &format!(
                    "result: SKIPPED (pancake2viper not found)  functions: {}",
                    names.len()
                ),
            );
        })?;
        report.note(format!("  ✓ Running pancake2viper: {}", tool.display()));
        report.note("");

        // `transpile-verify` also writes the Viper program, which is how the
        // run is checked for having verified anything at all.
        let viper = gen_dir.join("pancake.vpr");
        let mut cmd = Command::new(&tool);
        cmd.arg("transpile-verify")
            .arg("-")
            .arg(&viper)
            .args(self.args)
            .current_dir(gen_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Ok(cake) = std::env::var("PANCAKE2VIPER_CAKE") {
            cmd.env("CAKE_ML", cake);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to run {}", tool.display()))?;

        child
            .stdin
            .take()
            .expect("stdin requested as piped")
            .write_all(source.as_bytes())
            .with_context(|| format!("failed to write to {}'s stdin", tool.display()))?;

        let output = child
            .wait_with_output()
            .with_context(|| format!("failed to run {}", tool.display()))?;

        let program = fs::read_to_string(&viper).unwrap_or_default();
        let missing: Vec<String> = names
            .iter()
            .filter(|f| !program.contains(&format!("method f_{f}(")))
            .cloned()
            .collect();
        let ok = output.status.success() && missing.is_empty();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        report.stat(
            "contracts",
            &format!(
                "result: {}  functions: {}  transpiled: {}/{}  prover_time_s: {}",
                if ok { "PASS" } else { "FAIL" },
                names.len(),
                names.len() - missing.len(),
                names.len(),
                prover_time(&stdout).unwrap_or("—"),
            ),
        );
        let tail = if ok {
            Vec::new()
        } else if output.status.success() {
            vec![format!(
                "pancake2viper never transpiled {} — it drops what it cannot parse, and this cake's \
                 output is likely one of them; set PANCAKE2VIPER_CAKE to the transpiler's \
                 cake-toolchain revision",
                missing.join(", ")
            )]
        } else {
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
        };

        print_row(&PancakeResult { ok, tail }, report);

        if ok {
            Ok(())
        } else {
            bail!(
                "pancake2viper could not prove the project's Pancake contracts — the UPPAAL \
                 model assumes them, so its result would not hold of the code"
            )
        }
    }
}

/// Silicon's own verification time, in seconds: "… successfully in 1.45s.".
fn prover_time(stdout: &str) -> Option<&str> {
    let rest = &stdout[stdout.find("successfully in ")? + "successfully in ".len()..];
    rest.split_once('s').map(|(t, _)| t.trim())
}

/// The functions `source` exports, by name, outside comments.
fn exports(source: &str) -> Vec<String> {
    let mut code = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        rest = rest[start..]
            .find("*/")
            .map_or("", |end| &rest[start + end + 2..]);
    }
    code.push_str(rest);

    code.match_indices("export fun")
        .filter_map(|(i, _)| {
            let header = code[i + "export fun".len()..].split('(').next()?;
            header.split_whitespace().last().map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn prover_time_is_silicons_own_figure() {
        let out = "Transpilation done.\nSilicon 1.1-SNAPSHOT (7287259b@(detached))\n\
                   Silicon finished verification successfully in 1.45s.\n";
        assert_eq!(prover_time(out), Some("1.45"));
        assert_eq!(prover_time("Silicon found 1 error"), None);
    }

    #[test]
    fn exports_are_read_outside_comments() {
        let src = "/* an `export fun 1 ghost()` in prose */\n\
                   export fun 1 tally(1 r) { return r + 1; }\n\
                   fun 1 helper() { return 0; }\n\
                   export fun {1,1} pair(1 a) { return <a, a>; }\n";
        assert_eq!(exports(src), vec!["tally", "pair"]);
    }

    #[test]
    fn concatenation_leaves_includes_and_defines_unexpanded() {
        let dir = std::env::temp_dir().join(format!("fire-pancake-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("proj.fis"), "").unwrap();
        std::fs::write(
            dir.join("a.pnk"),
            "#include \"types.pnk\"\nexport fun 1 f() { return ROUNDS; }\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.pnk"), "export fun 1 g() { return 0; }\n").unwrap();

        let sources = Sources::discover(&dir).unwrap();
        let text = pancake_source(&sources, &dir.join("build/gen"))
            .unwrap()
            .expect("pnk files present");
        assert!(text.contains("#include \"types.pnk\""), "{text}");
        assert!(text.contains("return ROUNDS;"), "{text}");
        assert!(text.contains("f()"), "{text}");
        assert!(text.contains("g()"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// `pancake2viper` itself, on the real demo, when the toolchain is
    /// installed. Skipped otherwise: proving contracts is optional by
    /// design, and it needs `ViperTools`, a JVM and the `CakeML` compiler
    /// that a machine testing fic need not carry.
    ///
    /// The header comes from the real `fic`, so the test covers the FFI
    /// declarations fic generates. `verify_pancake` itself fails a run that
    /// never transpiled the demo's exports.
    #[test]
    fn pancake2viper_proves_the_demo_contracts() {
        let verifier = CodeVerifier::default();
        let Ok(tool) = verifier.find() else {
            eprintln!("skipping: pancake2viper not found ($PANCAKE2VIPER or PATH)");
            return;
        };
        eprintln!("using {}", tool.display());
        // This branch's fic, never an installed one: an older fic writes a
        // header without the FFI declarations the demo's calls need.
        let fic = std::env::var_os("FIRE_FIC").map_or_else(
            || {
                std::env::current_exe()
                    .unwrap()
                    .parent()
                    .and_then(Path::parent)
                    .expect("target/<profile>/deps/")
                    .join("fic")
            },
            PathBuf::from,
        );
        if !fic.exists() {
            eprintln!(
                "skipping: {} not built (`cargo build -p fic`)",
                fic.display()
            );
            return;
        }

        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("fire/ has a parent");
        let demo = repo.join("demo/pingpongpan");
        let dir = std::env::temp_dir().join(format!("fire-pancake-demo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["pingpongpan.fis", "ping.fi", "pong.fi", "pingpong.pnk"] {
            std::fs::copy(demo.join(f), dir.join(f)).expect("demo source");
        }
        let gen_dir = dir.join("build/gen");
        crate::fic::invoke_fic_xta(&fic, &dir, &dir.join("build/m.xml"))
            .expect("fic writes the model and the Pancake header");

        let sources = Sources::discover(&dir).unwrap();
        let source = pancake_source(&sources, &gen_dir)
            .unwrap()
            .expect("the copied .pnk is discovered");

        let result = verifier.verify_pancake(&source, &gen_dir, &mut Report::default());
        std::fs::remove_dir_all(&dir).ok();
        result.expect("pancake2viper proves the demo's contracts");
    }
}
