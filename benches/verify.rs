//! Verification metrics for one demo, reported per PR beside the compiler
//! checkpoints in `compile.rs`.
//!
//! Two numbers the compiler benchmarks cannot see: what the contract prover
//! had to discharge, and how large a state space the model checker had to
//! explore. A change that doubles either shows up nowhere else.
//!
//! **Both metrics are the tool's own reported figures, never wall clock.**
//! Measured on this demo, wall clock for the prover swings 2.13 s / 2.18 s /
//! 3.81 s across consecutive runs — 78%, nearly all of it JVM startup — while
//! Silicon's self-reported time is 1.43 / 1.42 / 1.43. The state counts are
//! exact. Wall clock here would be a noise generator, not a metric.
//!
//! `demo/pingpongpan` is the subject because it is the only demo with both a
//! contract prover and a model. It is a plain `main`, not a criterion harness:
//! these are seconds-long one-shots, and criterion's 100-sample machinery
//! would buy nothing but minutes.
//!
//! Each part is skipped, loudly and with a zero exit, when its tool is
//! absent — resolved as `fire` resolves it (`$PANCAKE2VIPER`, `$VERIFYTA`).
//! CI provisions the contract toolchain (`.github/scripts/pancake-toolchain.sh`)
//! but not verifyta, so there the model row reads SKIPPED.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fic::ast::{Fiducia, PdProgram};
use fic::foreign::pnk::ContractTable;
use fic::foreign::{ForeignLang, ForeignModules};
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::pass::symtab::build as build_symtab;

/// The demo these metrics describe.
const DEMO: &str = "pingpongpan";

/// The PDs of `DEMO`, in the order the `.fis` declares them.
const PDS: [&str; 2] = ["ping", "pong"];

/// Index into `<DEMO>.q` of the deadlock property — `A[] (deadlock imply
/// ping.rounds == ROUNDS)`. Deliberately not `A[] not deadlock`: the rally
/// terminates by design, so UPPAAL reports the intended final state as a
/// deadlock. The other queries are liveness/reachability and are not measured
/// here.
const DEADLOCK_QUERY: &str = "0";

fn demo_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("demo")
        .join(DEMO)
}

/// Where the model is written and read — `fire verify`'s own location, one
/// definition for both sides. Without `--output`, `fic --emit=xta` writes to
/// the project root instead, and a reader looking here would silently measure
/// whatever stale model an earlier `fire verify` left behind.
fn model_path(dir: &Path) -> PathBuf {
    dir.join(format!("build/{DEMO}.xml"))
}

fn main() {
    let dir = demo_dir();

    // The model and the generated `<DEMO>_types.pnk` the Pancake sources
    // `#include`. Emitting through the binary keeps this honest: it is the
    // same artefact `fire verify` would hand the tools.
    if let Err(e) = emit_model(&dir) {
        println!("verify contracts  demo: {DEMO}  result: SKIPPED ({e})");
        println!("verify model      demo: {DEMO}  result: SKIPPED ({e})");
        return;
    }

    contracts(&dir);
    model(&dir);
}

/// `fic --emit=xta`, invoked exactly as `fire verify` invokes it
/// (`fire/src/fic.rs`'s `invoke_fic_xta`), writing the model to
/// [`model_path`] and the generated `build/gen/*.pnk` beside it.
fn emit_model(dir: &Path) -> Result<(), String> {
    // Remove any previous model first: if the emit fails to write, the
    // reader must find nothing rather than a stale file that still verifies.
    let _ = fs::remove_file(model_path(dir));
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .arg(dir)
        .arg("--emit=xta")
        .arg("--output")
        .arg(model_path(dir))
        .output()
        .map_err(|e| format!("could not run fic: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "fic --emit=xta failed: {}",
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .next_back()
                .unwrap_or("no output")
                .trim()
        ))
    }
}

/// What the contract prover had to discharge, and how long Silicon says it
/// took. The function count comes from fic's own contract table rather than
/// the prover's output — a library call needs no toolchain, so the count is
/// reported even when the prover is missing.
fn contracts(dir: &Path) {
    let (functions, names) = contracts_declared();

    let Some(tool) = find_tool("PANCAKE2VIPER", "pancake2viper") else {
        println!(
            "verify contracts  demo: {DEMO}  result: SKIPPED (pancake2viper not found)  \
             functions: {functions}"
        );
        return;
    };

    let Some(source) = pancake_source(dir) else {
        println!("verify contracts  demo: {DEMO}  result: SKIPPED (no .pnk sources)");
        return;
    };

    // `current_dir` is the generated-header directory: pancake2viper runs its
    // own `cpp -P -C` with no `-I`, so the quoted include resolves only via
    // cpp's current-directory fallback. Same reasoning as fire's own call.
    let gen_dir = dir.join("build/gen");
    let viper = gen_dir.join("bench.vpr");
    let mut cmd = Command::new(&tool);
    cmd.arg("transpile-verify")
        .arg("-")
        .arg(&viper)
        .current_dir(&gen_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // CAKE_ML is the image build's cake; see fire's pan2viper.rs.
    if let Ok(cake) = std::env::var("PANCAKE2VIPER_CAKE") {
        cmd.env("CAKE_ML", cake);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            println!("verify contracts  demo: {DEMO}  result: SKIPPED (spawn failed: {e})");
            return;
        }
    };
    child
        .stdin
        .take()
        .expect("stdin requested as piped")
        .write_all(source.as_bytes())
        .expect("write the Pancake source");
    let out = child.wait_with_output().expect("wait for pancake2viper");

    let text = combined(&out);
    // A run that transpiled none of the exports verified an empty program.
    let program = fs::read_to_string(&viper).unwrap_or_default();
    let seen = names
        .iter()
        .filter(|n| program.contains(&format!("method f_{n}(")))
        .count();
    let result = if !out.status.success() {
        "FAIL".to_string()
    } else if seen < names.len() {
        format!("FAIL (transpiled {seen} of {})", names.len())
    } else {
        "PASS".to_string()
    };
    let prover_time = field(&text, "successfully in ", "s").unwrap_or_else(|| "—".to_string());

    println!(
        "verify contracts  demo: {DEMO}  result: {result}  functions: {functions}  \
         transpiled: {seen}/{}  prover_time_s: {prover_time}",
        names.len()
    );
}

/// How much state the deadlock property costs to check.
fn model(dir: &Path) {
    let Some(tool) = find_tool("VERIFYTA", "verifyta") else {
        println!("verify model      demo: {DEMO}  result: SKIPPED (verifyta not found)");
        return;
    };

    let xml = model_path(dir);
    let queries = dir.join(format!("{DEMO}.q"));

    // -u prints the exploration statistics; --query-index restricts the run
    // to the deadlock property alone.
    let out = match Command::new(&tool)
        .arg("-u")
        .arg("--query-index")
        .arg(DEADLOCK_QUERY)
        .arg(&xml)
        .arg(&queries)
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            println!("verify model      demo: {DEMO}  result: SKIPPED (spawn failed: {e})");
            return;
        }
    };

    let text = combined(&out);
    let result = if text.contains("Formula is satisfied") {
        "SATISFIED"
    } else if text.contains("Formula is NOT satisfied") {
        "NOT_SATISFIED"
    } else {
        "UNKNOWN"
    };

    let stored = stat(&text, "States stored").unwrap_or_else(|| "—".to_string());
    let explored = stat(&text, "States explored").unwrap_or_else(|| "—".to_string());
    let cpu_ms = stat(&text, "CPU user time used").unwrap_or_else(|| "—".to_string());

    println!(
        "verify model      demo: {DEMO}  query: deadlock  result: {result}  \
         states_stored: {stored}  states_explored: {explored}  cpu_time_ms: {cpu_ms}"
    );
}

/// The number of functions fic read a contract for — the prover's workload,
/// straight from the front end.
fn contracts_declared() -> (usize, Vec<String>) {
    let dir = demo_dir();
    let fis = dir.join(format!("{DEMO}.fis"));
    let mut system = parse_system(&fs::read_to_string(&fis).expect("read .fis")).expect("parse");
    system.filename = fis.display().to_string();

    let mut programs = Vec::new();
    let mut foreign = ForeignModules::new();
    for pd in PDS {
        let path = dir.join(format!("{pd}.fi"));
        let mut program =
            parse_program(&fs::read_to_string(&path).expect("read .fi")).expect("parse");
        program.filename = path.display().to_string();
        for import in &mut program.imports {
            let written = import.path().to_path_buf();
            if !foreign.contains(&written) {
                let file = dir.join(&written);
                let src = fs::read_to_string(&file).expect("read the import");
                foreign.insert(
                    parse_foreign(&src, &file, written.clone(), ForeignLang::Pancake)
                        .expect("read the import"),
                );
            }
            import.set_resolved(written);
        }
        programs.push(PdProgram {
            pd_name: pd.to_string(),
            program,
        });
    }

    let fiducia = Fiducia { system, programs };
    let table = build_symtab(&fiducia, &foreign).expect("symbol table");
    let contracts = ContractTable::build(&table).expect("contract table");
    let mut names: Vec<String> = PDS
        .iter()
        .flat_map(|pd| contracts.functions(pd))
        .map(|(_, c)| c.name.clone())
        .collect();
    names.sort();
    names.dedup();
    (contracts.function_count(), names)
}

/// Every `.pnk` of the project concatenated, as the prover's documented
/// multi-file idiom expects on stdin.
fn pancake_source(dir: &Path) -> Option<String> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let p = e.ok()?.path();
            (p.extension()? == "pnk").then_some(p)
        })
        .collect();
    if paths.is_empty() {
        return None;
    }
    paths.sort();

    // The generated header first, as fire prepends it: pancake2viper reads
    // its FFI declarations before cpp, so an #include never reaches it.
    let mut text =
        fs::read_to_string(dir.join(format!("build/gen/{DEMO}_types.pnk"))).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for p in paths {
        text.push_str(&fs::read_to_string(p).ok()?);
        if !text.ends_with('\n') {
            text.push('\n');
        }
    }
    Some(text)
}

/// A tool's stdout and stderr as one text: neither pancake2viper nor verifyta
/// keeps its results to one stream.
fn combined(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// A tool path resolved as `fire` resolves it: the environment variable
/// first, then `PATH`.
fn find_tool(var: &str, bin: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var(var) {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    which::which(bin).ok()
}

/// The value of a ` -- <name> : <value> <unit>` statistics line.
fn stat(text: &str, name: &str) -> Option<String> {
    text.lines()
        .find(|l| l.contains(name))
        .and_then(|l| l.split_once(':'))
        .map(|(_, v)| {
            v.split_whitespace()
                .next()
                .unwrap_or("—")
                .trim()
                .to_string()
        })
}

/// The text between `after` and the next `before`, on the line containing both.
fn field(text: &str, after: &str, before: &str) -> Option<String> {
    let start = text.find(after)? + after.len();
    let rest = &text[start..];
    let end = rest.find(before)?;
    Some(rest[..end].trim().to_string())
}
