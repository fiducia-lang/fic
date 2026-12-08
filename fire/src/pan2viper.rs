//! Concatenate the project's `.pnk` files and pipe them to `pancake2viper`,
//! whose CLI takes exactly one input. It runs its own `cpp -P -C` with no
//! `-I`, so `#include "gen/types.pnk"` resolves only from the current
//! directory: `current_dir(<project>/include)`, where `fic` wrote that header.
//!
//! The header is also prepended: pancake2viper reads `/@ method … @/`
//! declarations from its raw input, before `cpp`, so one reached only through
//! `#include` is never seen. The include guard keeps the second copy inert.
//!
//! A ring file (`ring.rs`) is no part of that program: it is proved in a run
//! of its own, against the model fic wrote for it and with fic's arguments
//! only, since a `--model` or a macro of the project's could change what is
//! proved.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

use crate::project::Sources;
use crate::ring::{Ring, MODEL_PATH};
use crate::verify::{print_row, CheckResult, CodeVerifier, Report, Verifier};

/// The project's Pancake program: its `.pnk` files but `ring`, the ring
/// file, which is proved apart. `None` if there is none.
pub fn pancake_source(
    sources: &Sources,
    include: &Path,
    ring: Option<&Path>,
) -> Result<Option<String>> {
    let Some(pnk_files) = sources.foreign.get("pnk") else {
        return Ok(None);
    };
    let same = |a: &Path, b: &Path| match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    let pnk_files: Vec<_> = pnk_files
        .iter()
        .filter(|f| !ring.is_some_and(|ring| same(f, ring)))
        .collect();
    if pnk_files.is_empty() {
        return Ok(None);
    }

    let mut text = String::new();
    let header = include.join("gen/types.pnk");
    if header.exists() {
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

/// pancake2viper, run with a `[[verify.code_verifier]]` entry's settings.
pub(crate) struct Pan2Viper<'a>(pub CodeVerifier<'a>);

impl Verifier for Pan2Viper<'_> {
    fn path(&self) -> Option<&str> {
        self.0.path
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
    label: String,
    ok: bool,
    tail: Vec<String>,
}

impl CheckResult for PancakeResult {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn passed(&self) -> bool {
        self.ok
    }

    fn detail(&self) -> Vec<String> {
        self.tail.iter().map(|l| format!("    {l}")).collect()
    }
}

/// One run of pancake2viper.
struct Run<'a> {
    /// Its row's label.
    label: String,
    /// Its line of the report file.
    stat: &'a str,
    /// The Viper program it writes, in the output directory.
    viper: &'a str,
    /// Its arguments after the two files.
    args: Vec<String>,
    /// What a failure means.
    failed: &'a str,
}

impl Pan2Viper<'_> {
    /// Run pancake2viper over the project's Pancake program `source` from
    /// `include`, writing the Viper program to `out_dir`.
    pub(crate) fn verify(
        &self,
        source: &str,
        include: &Path,
        out_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let run = Run {
            label: "Pancake".to_string(),
            stat: "contracts",
            viper: "pancake.vpr",
            args: self.0.args.to_vec(),
            failed: "pancake2viper could not prove the project's Pancake contracts — the UPPAAL \
                     model assumes them, so its result would not hold of the code",
        };
        self.run(&run, source, include, out_dir, report)
    }

    /// Prove the ring file against the model fic wrote for it. The
    /// project's arguments are not passed.
    pub(crate) fn verify_ring(
        &self,
        ring: &Ring,
        include: &Path,
        out_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let run = Run {
            label: format!("Pancake ring: {}, against fic's steps", ring.name),
            stat: "ring",
            viper: "ring.vpr",
            // The slot window covers every word of the pages, the header
            // words among them: an access is told apart by its width.
            args: ["--ignore-warnings", "--model", MODEL_PATH]
                .map(str::to_owned)
                .to_vec(),
            failed: "pancake2viper could not prove the ring file against fic's steps — the \
                     UPPAAL model's rings stand for that code, so its result would not hold of it",
        };
        self.run(&run, &ring.source, include, out_dir, report)
    }

    fn run(
        &self,
        run: &Run<'_>,
        source: &str,
        include: &Path,
        out_dir: &Path,
        report: &mut Report,
    ) -> Result<()> {
        let names = exports(source);
        let tool = self.find().inspect_err(|_| {
            report.stat(
                run.stat,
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
        fs::create_dir_all(out_dir)
            .with_context(|| format!("failed to create {}", out_dir.display()))?;
        let viper = out_dir.join(run.viper);
        let mut cmd = Command::new(&tool);
        cmd.arg("transpile-verify")
            .arg("-")
            .arg(&viper)
            .args(&run.args)
            .current_dir(include)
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
            run.stat,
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

        let label = run.label.clone();
        print_row(&PancakeResult { label, ok, tail }, report);

        if ok {
            Ok(())
        } else {
            bail!("{}", run.failed)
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
            "#include \"gen/types.pnk\"\nexport fun 1 f() { return ROUNDS; }\n",
        )
        .unwrap();
        std::fs::write(dir.join("b.pnk"), "export fun 1 g() { return 0; }\n").unwrap();

        let sources = Sources::discover(&dir).unwrap();
        let text = pancake_source(&sources, &dir.join("include"), None)
            .unwrap()
            .expect("pnk files present");
        assert!(text.contains("#include \"gen/types.pnk\""), "{text}");
        assert!(text.contains("return ROUNDS;"), "{text}");
        assert!(text.contains("f()"), "{text}");
        assert!(text.contains("g()"), "{text}");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// pancake2viper and this branch's fic, or `None` with a line saying
    /// which is missing: proving contracts needs `ViperTools`, a JVM and the
    /// `CakeML` compiler, which a machine testing fic need not carry.
    fn toolchain() -> Option<(Pan2Viper<'static>, PathBuf)> {
        let verifier = Pan2Viper(CodeVerifier::default());
        let Ok(tool) = verifier.find() else {
            eprintln!("skipping: pancake2viper not found ($PANCAKE2VIPER or PATH)");
            return None;
        };
        eprintln!("using {}", tool.display());
        // This branch's fic, never an installed one: an older fic writes
        // other headers.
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
            return None;
        }
        Some((verifier, fic))
    }

    /// `pancake2viper` itself, on the real demo, when the toolchain is
    /// installed. Skipped otherwise: proving contracts is optional by
    /// design, and it needs `ViperTools`, a JVM and the `CakeML` compiler
    /// that a machine testing fic need not carry.
    ///
    /// The header comes from the real `fic`, so the test covers the FFI
    /// declarations fic generates. `Pan2Viper::verify` itself fails a run that
    /// never transpiled the demo's exports.
    #[test]
    fn pancake2viper_proves_the_demo_contracts() {
        let Some((verifier, fic)) = toolchain() else {
            return;
        };

        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("fire/ has a parent");
        let demo = repo.join("demo/pingpongpan");
        let dir = std::env::temp_dir().join(format!("fire-pancake-demo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["pingpongpan.fis", "ping.fi", "pong.fi", "pingpong.pnk"] {
            std::fs::copy(demo.join(f), dir.join(f)).expect("demo source");
        }
        let include = dir.join("include");
        crate::fic::invoke_fic_xta(&fic, &dir, &[], &dir.join("build/m.xta"), false)
            .expect("fic writes the model and the Pancake header");

        let sources = Sources::discover(&dir).unwrap();
        let source = pancake_source(&sources, &include, None)
            .unwrap()
            .expect("the copied .pnk is discovered");

        let result = verifier.verify(
            &source,
            &include,
            &dir.join("build/gen"),
            &mut Report::default(),
        );
        std::fs::remove_dir_all(&dir).ok();
        result.expect("pancake2viper proves the demo's contracts");
    }

    /// The ring file of `demo/copier-pancake`, against the steps this
    /// branch's fic writes for it: proved as it is, and refused once it no
    /// longer makes the steps (the slot is never stored), though fic's rules
    /// for a ring file still pass, since the contracts are untouched.
    #[test]
    fn pancake2viper_proves_the_demo_ring_and_refuses_a_wrong_one() {
        let Some((verifier, fic)) = toolchain() else {
            return;
        };
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("fire/ has a parent");
        let demo = repo.join("demo/copier-pancake");
        let dir = std::env::temp_dir().join(format!("fire-ring-demo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["copier.fis", "virt.fi", "copy.fi", "client.fi", "ring.pnk"] {
            std::fs::copy(demo.join(f), dir.join(f)).expect("demo source");
        }
        let include = dir.join("include");
        let prove = || -> Result<()> {
            crate::fic::invoke_fic_xta(&fic, &dir, &[], &dir.join("build/m.xta"), false)?;
            let ring = crate::ring::find(&dir, &include)?.expect("fic wrote the ring's contracts");
            // The ring file is the demo's only Pancake.
            let sources = Sources::discover(&dir)?;
            assert!(pancake_source(&sources, &include, Some(&ring.file))?.is_none());
            verifier.verify_ring(
                &ring,
                &include,
                &dir.join("build/gen"),
                &mut Report::default(),
            )
        };
        let proved = prove();

        let path = dir.join("ring.pnk");
        let ring = std::fs::read_to_string(&path).unwrap();
        let store = "    !stw q + FIC_AT_SLOTS + 8 * slot, v;\n";
        assert!(ring.contains(store), "{ring}");
        std::fs::write(&path, ring.replacen(store, "", 1)).unwrap();
        let refused = prove();

        std::fs::remove_dir_all(&dir).ok();
        proved.expect("pancake2viper proves the demo's ring file");
        let err = refused.expect_err("a ring that never stores the slot");
        assert!(
            err.to_string()
                .contains("could not prove the ring file against fic's steps"),
            "{err}"
        );
    }
}
