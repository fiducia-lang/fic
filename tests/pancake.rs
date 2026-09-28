//! Integration tests for Pancake imports, exercised against `demo/pingpongpan`.
//!
//! No toolchain is involved: the Pancake reader scans the `.pnk` source for
//! the exported signatures and their `/@ … @/` contracts, and the contract
//! table is built from the symbol table. Contract *proving*
//! (`pancake2viper`) is not fic's job, so it is not exercised here.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fic::ast::{Fiducia, PdProgram};
use fic::foreign::{ForeignLang, ForeignModules};
use fic::pancake::ContractTable;
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::pass::symtab::build as build_symtab;

/// The demo these tests run against.
const DEMO: &str = "pingpongpan";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn demo_dir() -> PathBuf {
    manifest_dir().join("demo").join(DEMO)
}

fn temp(name: &str) -> PathBuf {
    env::temp_dir().join(format!("fic-{DEMO}-{name}"))
}

/// Parse the demo the way the CLI does: one `.fis` plus one `.fi` per PD,
/// the PD name coming from the file stem, each import read into the store
/// under the path it is written with.
fn project() -> (Fiducia, ForeignModules) {
    let dir = demo_dir();
    let fis = dir.join(format!("{DEMO}.fis"));
    let mut system =
        parse_system(&fs::read_to_string(&fis).expect("read .fis")).expect("parse .fis");
    system.filename = fis.display().to_string();

    let mut programs = Vec::new();
    let mut foreign = ForeignModules::new();
    for pd in ["ping", "pong"] {
        let path = dir.join(format!("{pd}.fi"));
        let mut program =
            parse_program(&fs::read_to_string(&path).expect("read .fi")).expect("parse .fi");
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
    (Fiducia { system, programs }, foreign)
}

/// The front end accepts a project with Pancake imports and checks its call
/// sites, with no Pancake toolchain installed or configured.
#[test]
fn test_pingpongpan_front_end_needs_no_toolchain() {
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

/// The heart of the demo: one summary per contracted function, bound to
/// the Fiducia call's arguments, read from the source alone.
#[test]
fn test_pingpongpan_contracts() {
    let (fiducia, foreign) = project();
    let table = build_symtab(&fiducia, &foreign).expect("symbol table");
    let contracts = ContractTable::build(&table).expect("contracts build");

    assert!(contracts.is_pancake_alias("ping", "io"));
    assert!(contracts.is_pancake_alias("pong", "io"));
    assert!(!contracts.is_pancake_alias("ping", "eth"));
    assert_eq!(contracts.function_count(), 8, "four exports, two PDs");

    // `ensures retval == r + 1`, with the call's argument for `r`.
    let tally = contracts
        .contract("ping", "io", "tally")
        .expect("tally is exported");
    let summary = tally.summary.as_ref().expect("tally is deterministic");
    let bound = tally.bind(&["rounds".to_string()]).expect("arity 1");
    assert_eq!(summary.to_uppaal(&bound), "(rounds) + (1)");

    // `ensures retval == (r < ROUNDS ? 1 : 0)`: ROUNDS stays the constant the
    // model declares; the `? 1 : 0` drops in boolean position.
    let keep_playing = contracts
        .contract("ping", "io", "keep_playing")
        .expect("keep_playing is exported");
    let summary = keep_playing.summary.as_ref().expect("deterministic");
    let bound = keep_playing.bind(&["rounds".to_string()]).expect("arity 1");
    assert_eq!(summary.to_uppaal_bool(&bound), "(rounds) < (ROUNDS)");

    // FFI calls carry no `retval` contract: nothing to summarise, and they
    // are impure.
    let say_ping = contracts
        .contract("ping", "io", "say_ping")
        .expect("say_ping is exported");
    assert!(say_ping.summary.is_none());
    assert!(say_ping.impurity.is_some());
    assert!(contracts.contract("pong", "io", "say_pong").is_some());
}

/// `--emit=xta` builds the contract table, reports it, and prints the model
/// with the summaries (byte for byte: `tests/uppaal/pingpongpan/expected.xml`).
#[test]
fn test_pingpongpan_xta_reads_contracts() {
    let out = temp("cli.xml");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "fic --emit=xta failed: {stderr}");
    assert!(
        stderr.contains("Summarised 8 Pancake function(s)"),
        "{stderr}"
    );
    assert!(out.is_file(), "expected {}", out.display());
    let _ = fs::remove_file(&out);
}

/// Every file the tests reference exists (a rename should fail here, not in
/// an assertion further down).
#[test]
fn test_fixtures_present() {
    for path in [
        demo_dir().join(format!("{DEMO}.fis")),
        demo_dir().join("ping.fi"),
        demo_dir().join("pong.fi"),
        demo_dir().join("pingpong.pnk"),
    ] {
        assert!(Path::new(&path).is_file(), "missing {}", path.display());
    }
}
