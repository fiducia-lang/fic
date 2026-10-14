//! Integration tests for Pancake imports, exercised against `demo/pingpongpan`.
//!
//! No toolchain is involved: the Pancake reader scans the `.pnk` source for
//! the exported signatures and their `/@ … @/` contracts, and the contract
//! table is built over `rast`. Contract *proving*
//! (`pancake2viper`) is not fic's job, so it is not exercised here.

mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fic::ast::{Fiducia, PdProgram};
use fic::foreign::contract::Term;
use fic::foreign::extract;
use fic::foreign::{ForeignLang, ForeignModules};
use fic::frontend::front_end;
use fic::parser::{parse_foreign, parse_program, parse_system};
use fic::rast::{ForeignFnRef, Idx, ModuleId, Rast};

use common::manifest_dir;

/// The demo these tests run against.
const DEMO: &str = "pingpongpan";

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
                    parse_foreign(&src, &file, written.clone(), ForeignLang::Pancake, &[])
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

/// The heart of the demo: one contract per exported function, its
/// deterministic retval bound to the Fiducia call's arguments, read from
/// the source alone.
#[test]
fn test_pingpongpan_contracts() {
    let (fiducia, foreign) = project();
    let front = front_end(&fiducia, foreign).expect("front end");
    let contracts = extract(&front.rast, &front.tast).expect("contracts build");

    // Both PDs import `pingpong.pnk`: one file, four contracts.
    assert_eq!(front.rast.modules.len(), 1);
    assert_eq!(contracts.function_count(), 4, "four exports");
    let named = |name| named(&front.rast, name);

    // `ensures retval == r + 1`, over the function's own parameter `r` — the
    // declared UPPAAL function takes real arguments, no substitution here.
    let tally = contracts
        .contract(named("tally"))
        .expect("tally is contracted");
    let retval = tally.retval.as_ref().expect("tally is deterministic");
    assert_eq!(
        *retval,
        Term::binary("+", Term::Param("r".into()), Term::Int(1))
    );

    // `ensures retval == (r < ROUNDS ? 1 : 0)`: ROUNDS stays the constant the
    // model declares.
    let keep_playing = contracts
        .contract(named("keep_playing"))
        .expect("keep_playing is contracted");
    let retval = keep_playing.retval.as_ref().expect("deterministic");
    assert_eq!(
        *retval,
        Term::Ternary {
            cond: Box::new(Term::binary(
                "<",
                Term::Param("r".into()),
                Term::Param("ROUNDS".into())
            )),
            then: Box::new(Term::Int(1)),
            els: Box::new(Term::Int(0)),
        }
    );

    // FFI calls carry no `retval` contract: nothing to extract as a value,
    // and they are impure.
    let say_ping = contracts
        .contract(named("say_ping"))
        .expect("say_ping is contracted");
    assert!(say_ping.retval.is_none());
    assert!(say_ping.impurity.is_some());
    assert!(contracts.contract(named("say_pong")).is_some());
}

/// `pingpong.pnk`'s function `name`.
fn named(rast: &Rast, name: &str) -> ForeignFnRef {
    let module = ModuleId::new(0);
    let index = rast.modules[module].ffi.iter().position(|f| f.name == name);
    ForeignFnRef {
        module,
        index: u32::try_from(index.expect("exported")).unwrap(),
    }
}

/// `--emit=xta` builds the contract table, reports it, and prints the model
/// with the contracts declared as functions (byte for byte:
/// `tests/uppaal/pingpongpan/expected.xml`).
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
    assert!(stderr.contains("Read 4 Pancake contract(s)"), "{stderr}");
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
