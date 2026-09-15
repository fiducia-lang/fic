//! Integration tests for `demo/ivpump`: the IV-pump handshake over Fiducia
//! channels, with non-deterministic Pancake contracts.
//!
//! Same three layers as `pancake_emit.rs`. The cake-free snapshot test is
//! the one that matters in CI: from a captured `cake --explore` listing it
//! checks that a contract bounding `retval` to `{CMD_DEGAS, CMD_INFUSE}`
//! becomes a UPPAAL `select` on the event's edge and a parameter of the
//! event function — the environment's choice, explored exhaustively — and
//! that the ghost field `gv.cmd_val` the shared-memory model gives the
//! command word becomes a global the keypad writes and the pump reads.
//! Refresh the snapshot with `UPDATE_EXPECTED=1 cargo test --test ivpump_emit`.

mod common;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use common::{assert_queries_hold, cake, cake_on_path, fic_bin, live_explore, Demo};
use fic::pancake::{contracts_from_explore, ContractTable};
use fic::uppaal::emit_with_contracts;

const DEMO: Demo = Demo {
    name: "ivpump",
    pds: &["keypad", "pump"],
};

/// Queries in `demo/ivpump/ivpump.q`.
const QUERY_COUNT: u32 = 10;

// ----- cake-free ---------------------------------------------------------

#[test]
fn front_end_needs_no_cake() {
    let output = Command::new(fic_bin())
        .args([
            DEMO.dir().to_str().unwrap(),
            "--check",
            // ready/done form a 2-cycle; the .q file is the deadlock authority.
            "--allow-wf2-cycles",
        ])
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "fic --check failed: {stderr}");
    assert!(stderr.contains("Type-checked"), "{stderr}");
}

/// The C backend declares each PD's Pancake calls, both units carry the
/// runtime glue, and the data layer reaches Pancake in decimal (Pancake has
/// no hex literals).
#[test]
fn emit_c_declares_each_pds_calls() {
    let out_dir = DEMO.temp("gen-c");
    let _ = fs::remove_dir_all(&out_dir);
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=c", "-o"])
        .arg(&out_dir)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "fic --emit=c failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let keypad = fs::read_to_string(out_dir.join("keypad.c")).expect("read keypad.c");
    assert!(
        keypad.contains("extern uint64_t next_key(uint64_t);"),
        "{keypad}"
    );
    assert!(
        keypad.contains("extern uint64_t write_command(uint64_t);"),
        "{keypad}"
    );
    assert!(!keypad.contains("extern uint64_t read_command"), "{keypad}");
    assert!(keypad.contains("key = next_key(issued);"), "{keypad}");
    assert!(keypad.contains("fic_pancake_init();"), "{keypad}");

    let pump = fs::read_to_string(out_dir.join("pump.c")).expect("read pump.c");
    assert!(
        pump.contains("extern uint64_t read_command(void);"),
        "{pump}"
    );
    assert!(pump.contains("extern uint64_t act(uint64_t);"), "{pump}");
    assert!(pump.contains("cmd = read_command();"), "{pump}");

    let types = fs::read_to_string(out_dir.join("ivpump_types.pnk")).expect("read types.pnk");
    assert!(types.contains("#define COMMAND_ADDR 33562624"), "{types}");
    assert!(types.contains("#define MAX_CMDS 4"), "{types}");
    assert!(
        !types.contains("0x"),
        "Pancake cannot read hex literals:\n{types}"
    );

    let _ = fs::remove_dir_all(&out_dir);
}

/// The heart of the demo: non-deterministic contracts become `select`
/// edges, ghost-field effects become updates of a global, deterministic
/// assignments stay assignments, and the whole model matches the committed
/// snapshot — all without the `CakeML` toolchain.
#[test]
fn xta_snapshot_from_fixture() {
    let fiducia = DEMO.project();
    let listing = DEMO.fixture("explore.sexp");
    let preprocessed = DEMO.fixture("pp.pnk");
    let contracts =
        contracts_from_explore(&fiducia, |_| Ok((listing.clone(), preprocessed.clone())))
            .expect("contracts load");

    let out = DEMO.temp("fixture.xml");
    emit_with_contracts(&fiducia, &contracts, out.to_str().unwrap()).expect("emit");
    let generated = fs::read_to_string(&out).expect("read generated model");

    // The key press is the environment's choice: one select per read_key
    // edge (Init and Notified) and nowhere else.
    assert_eq!(
        generated
            .matches("<label kind=\"select\">sel_0 : int[1,2]</label>")
            .count(),
        2,
        "the two read_key edges should select over {{1,2}}:\n{generated}"
    );
    assert!(
        generated.contains("void read_key(int sel_0) {"),
        "{generated}"
    );
    assert!(generated.contains("key = sel_0;"), "{generated}");
    // The command word's ghost value is a global: `write_command` ensures
    // `gv.cmd_val == k`, `read_command` ensures `retval == gv.cmd_val`.
    assert!(
        generated.contains("int cmd_val = 0; // shared-memory ghost field"),
        "{generated}"
    );
    assert!(generated.contains("cmd_val = key;"), "{generated}");
    assert!(generated.contains("void take() {"), "{generated}");
    assert!(generated.contains("cmd = cmd_val;"), "{generated}");
    assert!(!generated.contains("void take(int"), "{generated}");
    // The actuator's input is observed too — `act` ensures `gv.acted == c`
    // — and `handled` counts actuations, not reads.
    assert!(
        generated.contains("int acted = 0; // shared-memory ghost field"),
        "{generated}"
    );
    assert!(generated.contains("acted = cmd;"), "{generated}");
    assert!(
        generated.contains("void take() {\n    cmd = cmd_val;\n}"),
        "{generated}"
    );
    // The two command sequences as base-3 numerals, for the whole-run
    // prefix queries — plain Fiducia arithmetic.
    assert!(generated.contains("issued_seq = "), "{generated}");
    assert!(generated.contains("acted_seq = "), "{generated}");
    // The budget guard rides on the same edge as the select.
    assert!(
        generated.contains("(issued) &lt; (MAX_CMDS)"),
        "{generated}"
    );
    // Counting is plain Fiducia.
    assert!(
        generated.contains("issued = (issued) + (1);"),
        "{generated}"
    );
    assert!(
        generated.contains("handled = (handled) + (1);"),
        "{generated}"
    );

    DEMO.check_snapshot(&generated, "fixture");
    let _ = fs::remove_file(&out);
}

/// Without contracts the same calls collapse to the opaque C encoding.
#[test]
fn without_contracts_calls_are_opaque() {
    let fiducia = DEMO.project();
    let out = DEMO.temp("opaque.xml");
    emit_with_contracts(&fiducia, &ContractTable::default(), out.to_str().unwrap()).expect("emit");
    let generated = fs::read_to_string(&out).expect("read generated model");
    assert!(
        generated.contains("key = /* io.next_key() */ 0;"),
        "{generated}"
    );
    assert!(!generated.contains("kind=\"select\""), "{generated}");
    let _ = fs::remove_file(&out);
}

/// A non-deterministic predicate in a guard is refused with a pointer to
/// the pattern that works (assign in an event, guard on the variable).
#[test]
fn nondeterministic_guard_is_refused() {
    let dir = DEMO.temp("nondet-guard");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for entry in fs::read_dir(DEMO.dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
        }
    }
    let keypad = dir.join("keypad.fi");
    let source = fs::read_to_string(&keypad).unwrap().replace(
        "[issued < MAX_CMDS] read_key",
        "[io.next_key(issued) == CMD_DEGAS] read_key",
    );
    fs::write(&keypad, source).unwrap();

    let fiducia = {
        let mut f = DEMO.project();
        let idx = f
            .programs
            .iter()
            .position(|p| p.pd_name == "keypad")
            .unwrap();
        let text = fs::read_to_string(dir.join("keypad.fi")).unwrap();
        f.programs[idx].program = fic::parser::parse_program(&text).unwrap();
        f
    };
    let listing = DEMO.fixture("explore.sexp");
    let preprocessed = DEMO.fixture("pp.pnk");
    let err = contracts_from_explore(&fiducia, |_| Ok((listing.clone(), preprocessed.clone())))
        .expect_err("a select-valued guard must be rejected")
        .to_string();
    assert!(
        err.contains("only bounds `retval` non-deterministically"),
        "{err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

// ----- `CakeML`-gated ------------------------------------------------------

#[test]
fn explorer_fixture_is_current() {
    let Some(cake) = cake() else {
        eprintln!("CAKE_ML unset — skipping explorer fixture drift check");
        return;
    };
    let live = live_explore(&cake, &DEMO.fixture_path("pp.pnk"));
    assert_eq!(
        live.trim_end(),
        DEMO.fixture("explore.sexp").trim_end(),
        "tests/pancake/ivpump.explore.sexp is stale — regenerate it from \
         `cake --pancake --explore < tests/pancake/ivpump.pp.pnk`"
    );
}

#[test]
fn xta_cli_matches_snapshot() {
    if cake().is_none() {
        eprintln!("CAKE_ML unset — skipping live --emit=xta test");
        return;
    }
    let out = DEMO.temp("cli.xml");
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "fic --emit=xta failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = fs::read_to_string(&out).expect("read generated model");
    DEMO.check_snapshot(&generated, "cli");
    // Both PDs' programs are left for pancake2viper; they are the same file.
    let keypad = DEMO.dir().join("build/gen/keypad_pancake.pnk");
    let pump = DEMO.dir().join("build/gen/pump_pancake.pnk");
    assert!(keypad.is_file() && pump.is_file());
    assert_eq!(
        fs::read_to_string(&keypad).unwrap(),
        fs::read_to_string(&pump).unwrap()
    );
    let _ = fs::remove_file(&out);
}

// ----- verifyta-gated ----------------------------------------------------

#[test]
fn queries_hold() {
    let Some(verifyta) = env::var_os("FIC_VERIFYTA").map(PathBuf::from) else {
        eprintln!("FIC_VERIFYTA unset — skipping verifyta tests");
        return;
    };
    assert_queries_hold(
        &verifyta,
        &DEMO.expected_xml(),
        &DEMO.dir().join("ivpump.q"),
        QUERY_COUNT,
    );
}

// ----- image-gated -------------------------------------------------------

#[test]
fn image_builds() {
    if env::var("GCC").is_err() || env::var("LD").is_err() {
        eprintln!("image_builds: SKIPPED — GCC/LD cross-compiler env vars not set");
        return;
    }
    if cake().is_none() {
        eprintln!("image_builds: SKIPPED — CAKE_ML not set");
        return;
    }
    let img = DEMO.temp("image.img");
    let output = Command::new(fic_bin())
        .args([
            DEMO.dir().to_str().unwrap(),
            "--board",
            "qemu_virt_aarch64",
            "--build-profile",
            "debug",
            "--allow-wf2-cycles",
            "--output",
        ])
        .arg(&img)
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "image generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(img.exists(), "image not written: {}", img.display());
    assert!(DEMO.dir().join("build/keypad_pnk.o").is_file());
    assert!(DEMO.dir().join("build/pump_pnk.o").is_file());
    let _ = fs::remove_file(&img);
}

#[test]
fn missing_cake_is_reported() {
    if cake_on_path() {
        eprintln!("`cake` is on PATH — skipping missing-toolchain test");
        return;
    }
    let out = DEMO.temp("nocake.xml");
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(!output.status.success(), "expected failure without cake");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("CAKE_ML"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fixtures_present() {
    for path in [
        DEMO.dir().join("ivpump.fis"),
        DEMO.dir().join("ivpump.pnk"),
        DEMO.dir().join("ivpump.vpr"),
        DEMO.dir().join("ivpump_ffi.c"),
        DEMO.dir().join("ivpump.q"),
        DEMO.fixture_path("pp.pnk"),
        DEMO.fixture_path("explore.sexp"),
    ] {
        assert!(path.is_file(), "missing {}", path.display());
    }
}
