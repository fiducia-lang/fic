//! Concatenate the project's `.pnk` files and pipe them to
//! `pancake2viper verify -`, matching its own documented multi-file idiom
//! (`cat foo.pnk bar.pnk | pancake2viper verify -`; its CLI takes exactly
//! one input). It pipes that input through its own `cpp -P -C` with no `-I`
//! flags either way, so a quoted `#include "<project>_types.pnk"` only
//! resolves via cpp's current-directory fallback — hence `current_dir(gen_dir)`
//! below, where `fic` wrote that header.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use crate::config::CodeVerifierSection;
use crate::project::Sources;
use crate::verify::{print_row, CheckResult, Report, Verifier};

pub fn pancake_source(sources: &Sources) -> Result<Option<String>> {
    let Some(pnk_files) = sources.foreign.get("pnk") else {
        return Ok(None);
    };
    if pnk_files.is_empty() {
        return Ok(None);
    }

    let mut text = String::new();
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
        let tool = self.find()?;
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
        let missing: Vec<String> = exports(source)
            .into_iter()
            .filter(|f| !program.contains(&format!("method f_{f}(")))
            .collect();
        let ok = output.status.success() && missing.is_empty();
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
        let text = pancake_source(&sources)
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
    /// This is the only test that reaches the `Command::new` above. Without
    /// it the whole Pancake proving path — and the demo's own parseability —
    /// is exercised by nothing.
    #[test]
    fn pancake2viper_proves_the_demo_contracts() {
        let verifier = CodeVerifier::default();
        let Ok(tool) = verifier.find() else {
            eprintln!("skipping: pancake2viper not found ($PANCAKE2VIPER or PATH)");
            return;
        };
        eprintln!("using {}", tool.display());

        // A copy of the demo rather than the demo in place: the generated
        // header lives under an ignored `build/` that a bare checkout has
        // not got, and `discover` skips `build` anyway, so the copy carries
        // its own. ROUNDS matches `pingpongpan.fis`.
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("fire/ has a parent");
        let demo = repo.join("demo/pingpongpan/pingpong.pnk");

        let dir = std::env::temp_dir().join(format!("fire-pancake-demo-{}", std::process::id()));
        let gen_dir = dir.join("build/gen");
        std::fs::create_dir_all(&gen_dir).unwrap();
        std::fs::write(dir.join("pingpongpan.fis"), "").unwrap();
        std::fs::copy(&demo, dir.join("pingpong.pnk")).expect("the demo's Pancake source");
        std::fs::write(
            gen_dir.join("pingpongpan_types.pnk"),
            "#ifndef FIC_PINGPONGPAN_TYPES_PNK\n\
             #define FIC_PINGPONGPAN_TYPES_PNK\n\
             #define ROUNDS 5\n\
             #endif\n",
        )
        .unwrap();

        let sources = Sources::discover(&dir).unwrap();
        let source = pancake_source(&sources)
            .unwrap()
            .expect("the copied .pnk is discovered");

        let result = verifier.verify_pancake(&source, &gen_dir, &mut Report::default());
        std::fs::remove_dir_all(&dir).ok();
        result.expect("pancake2viper proves the demo's contracts");
    }
}
