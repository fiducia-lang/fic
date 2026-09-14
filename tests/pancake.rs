//! Integration tests for Pancake imports, exercised against `demo/pingpongpan`.
//!
//! Two layers, so the interesting part runs everywhere:
//!
//! 1. **Cake-free (always run):** the front end accepts the demo without any
//!    Pancake toolchain, and the contract table built from a *captured*
//!    `cake --explore` listing (`tests/pancake/pingpongpan.explore.sexp`)
//!    carries the summaries the demo's calls need. So CI checks the
//!    listing-to-contract path without the CakeML toolchain.
//!
//! 2. **`CAKE_ML`-gated:** the live compiler's listing still matches the
//!    fixture (drift check), and `--emit=xta` runs the real pipeline —
//!    preprocess, `cake --explore`, call-site checks.
//!
//! Contract *proving* (`pancake2viper`) is not fic's job, so it is not
//! exercised here.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fic::ast::{Fiducia, PdProgram};
use fic::pancake::contracts_from_explore;
use fic::parser::{parse_program, parse_system};

/// The demo these tests run against.
const DEMO: &str = "pingpongpan";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn demo_dir() -> PathBuf {
    manifest_dir().join("demo").join(DEMO)
}

fn fixture(name: &str) -> String {
    let path = manifest_dir().join("tests/pancake").join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn temp(name: &str) -> PathBuf {
    env::temp_dir().join(format!("fic-{DEMO}-{name}"))
}

/// Parse the demo the way the CLI does: one `.fis` plus one `.fi` per PD,
/// the PD name coming from the file stem.
fn project() -> Fiducia {
    let dir = demo_dir();
    let fis = dir.join(format!("{DEMO}.fis"));
    let mut system =
        parse_system(&fs::read_to_string(&fis).expect("read .fis")).expect("parse .fis");
    system.filename = fis.display().to_string();

    let mut programs = Vec::new();
    for pd in ["ping", "pong"] {
        let path = dir.join(format!("{pd}.fi"));
        let mut program =
            parse_program(&fs::read_to_string(&path).expect("read .fi")).expect("parse .fi");
        program.filename = path.display().to_string();
        programs.push(PdProgram {
            pd_name: pd.to_string(),
            program,
        });
    }
    Fiducia { system, programs }
}

// ----- cake-free ---------------------------------------------------------

/// The front end accepts a project with Pancake imports without any
/// Pancake toolchain: `--check` never reads contracts.
#[test]
fn test_pingpongpan_front_end_needs_no_cake() {
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([
            demo_dir().to_str().unwrap(),
            "--check",
            // ping <-> pong is a 2-cycle in the channel graph.
            "--allow-wf2-cycles",
        ])
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "fic --check failed: {stderr}");
    assert!(stderr.contains("Type-checked"), "{stderr}");
}

/// The heart of the demo: the explorer listing yields one summary per
/// contracted function, bound to the Fiducia call's arguments. Built from a
/// captured listing, so it runs without the CakeML toolchain.
#[test]
fn test_pingpongpan_contracts_from_fixture() {
    let fiducia = project();
    let listing = fixture("pingpongpan.explore.sexp");
    let preprocessed = fixture("pingpongpan.pp.pnk");
    let contracts =
        contracts_from_explore(&fiducia, |_| Ok((listing.clone(), preprocessed.clone())))
            .expect("contracts load");

    assert!(contracts.is_pancake_alias("ping", "io"));
    assert!(contracts.is_pancake_alias("pong", "io"));
    assert!(!contracts.is_pancake_alias("ping", "eth"));

    // `ensures retval == r + 1`, with the call's argument for `r`.
    let tally = contracts
        .contract("ping", "io", "tally")
        .expect("tally is exported");
    let summary = tally.summary.as_ref().expect("tally is deterministic");
    let bound = tally.bind(&["rounds".to_string()]).expect("arity 1");
    assert_eq!(summary.to_uppaal(&bound), "(rounds) + (1)");

    // `ensures retval == (r < ROUNDS ? 1 : 0)`: ROUNDS folded to 5 by the
    // preprocessor, the `? 1 : 0` dropped in boolean position.
    let keep_playing = contracts
        .contract("ping", "io", "keep_playing")
        .expect("keep_playing is exported");
    let summary = keep_playing.summary.as_ref().expect("deterministic");
    let bound = keep_playing.bind(&["rounds".to_string()]).expect("arity 1");
    assert_eq!(summary.to_uppaal_bool(&bound), "(rounds) < (5)");

    // FFI calls carry no `retval` contract: nothing to summarise.
    let say_ping = contracts
        .contract("ping", "io", "say_ping")
        .expect("say_ping is exported");
    assert!(say_ping.summary.is_none());
    assert!(contracts.contract("pong", "io", "say_pong").is_some());
}

// ----- CakeML-gated ------------------------------------------------------

/// Path to the `cake` binary, or `None` when the toolchain is not configured.
fn cake() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("CAKE_ML")?);
    assert!(
        path.exists(),
        "CAKE_ML points at {} which does not exist",
        path.display()
    );
    Some(path)
}

/// The captured listing still matches what the compiler produces, so the
/// cake-free tests above are checking today's format.
#[test]
fn test_explorer_fixture_is_current() {
    let Some(cake) = cake() else {
        eprintln!("CAKE_ML unset — skipping explorer fixture drift check");
        return;
    };
    let source = manifest_dir().join("tests/pancake/pingpongpan.pp.pnk");
    let output = Command::new(&cake)
        .args(["--pancake", "--explore"])
        .stdin(fs::File::open(&source).expect("open fixture source"))
        .output()
        .expect("run cake");
    assert!(
        output.status.success(),
        "cake --explore failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let initial: String = stdout
        .split("\n# after")
        .next()
        .expect("initial program section")
        .to_string();
    let want = fixture("pingpongpan.explore.sexp");
    assert_eq!(
        initial.trim_end(),
        want.trim_end(),
        "tests/pancake/pingpongpan.explore.sexp is stale — regenerate it from \
         `cake --pancake --explore < tests/pancake/pingpongpan.pp.pnk`"
    );
}

/// The real pipeline — preprocess, `cake --explore`, check the call sites —
/// runs under `--emit=xta` and leaves the exact program it read.
#[test]
fn test_pingpongpan_xta_reads_contracts() {
    if cake().is_none() {
        eprintln!("CAKE_ML unset — skipping live --emit=xta test");
        return;
    }
    let out = temp("cli.xml");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .output()
        .expect("run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "fic --emit=xta failed: {stderr}");
    assert!(stderr.contains("Pancake function(s)"), "{stderr}");

    let pp = demo_dir().join("build/gen/ping_pancake.pnk");
    assert!(pp.is_file(), "expected {}", pp.display());
    let _ = fs::remove_file(&out);
}

/// A `.pnk` import without `CAKE_ML` (or `cake` on PATH) fails loudly at
/// `--emit=xta`, naming the variable — never silently skipping the contracts.
#[test]
fn test_missing_cake_is_reported() {
    if which_cake_on_path() {
        eprintln!("`cake` is on PATH — skipping missing-toolchain test");
        return;
    }
    let out = temp("nocake.xml");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(!output.status.success(), "expected failure without cake");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("CAKE_ML"), "{stderr}");
}

fn which_cake_on_path() -> bool {
    env::var_os("PATH")
        .is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join("cake").is_file()))
}

/// Every file the tests reference exists (a rename should fail here, not in
/// an assertion further down).
#[test]
fn test_fixtures_present() {
    for path in [
        demo_dir().join(format!("{DEMO}.fis")),
        demo_dir().join("pingpong.pnk"),
        manifest_dir().join("tests/pancake/pingpongpan.pp.pnk"),
        manifest_dir().join("tests/pancake/pingpongpan.explore.sexp"),
    ] {
        assert!(Path::new(&path).is_file(), "missing {}", path.display());
    }
}
