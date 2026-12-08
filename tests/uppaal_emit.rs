//! Integration tests for `--emit=xta`, exercised against the ping-pong demo
//! and its Pancake twin, and against `demo/copier-pancake` for a ring a
//! Pancake file works.
//!
//! Two layers:
//!
//! 1. **Snapshot test (always run):** generate the UPPAAL XTA model for
//!    `demo/pingpong/` via the CLI and assert byte-equality with the
//!    committed `tests/uppaal/pingpong/expected.xta`. Queries are
//!    user-authored (`demo/pingpong/spec/pingpong.q`), not generated, so they
//!    have no snapshot. To regenerate after an intentional change:
//!
//!    ```text
//!    UPDATE_EXPECTED=1 cargo test test_pingpong_xta_snapshot
//!    ```
//!
//! 2. **`verifyta` tests (env-gated):** with a `verifyta` binary at
//!    `$VERIFYTA` or on `PATH` (what `fire` reads too), run it on the
//!    generated model + the fixture's user-authored query file and assert
//!    the expected verdict. Otherwise the tests are skipped (printing a
//!    notice).

mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{fic_bin, manifest_dir, verify_in_verifyta, verifyta};

/// The demo the XTA tests run against.
const DEMO: &str = "pingpong";

/// Source directory (`demo/pingpong/`).
fn source() -> PathBuf {
    manifest_dir().join("demo").join(DEMO)
}

/// Run `fic <input> --emit=xta [--pretty] -o <out>` and return the captured
/// stderr (for diagnostics on failure). Asserts the exit status is success.
fn run_emit_xta(input: &Path, out: &Path, pretty: bool) -> String {
    let mut cmd = Command::new(fic_bin());
    cmd.arg(input.as_os_str()).arg("--emit=xta");
    if pretty {
        cmd.arg("--pretty");
    }
    let output = cmd
        .arg("-o")
        .arg(out.as_os_str())
        .output()
        .expect("failed to run fic");

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "fic --emit=xta failed: {stderr}");
    stderr
}

/// The C demo's snapshot has its contracts in it, so it needs Frama-C with
/// the plugin; without them the calls are opaque by design, not a regression.
#[test]
fn test_pingpong_xta_snapshot() {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with the fic-acsl plugin not found; the C demo's ACSL cannot be read");
        return;
    }
    snapshot(DEMO);
}

/// `frama-c` on `$FRAMAC` or `PATH`, with the `fic-acsl` plugin (the option
/// is unknown without it).
fn frama_c_available() -> bool {
    let binary = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(binary);
    if let Ok(plugin) = env::var("FIC_ACSL_PLUGIN") {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The Pancake twin of the demo: the same model, except that `tally`'s and
/// `keep_playing`'s effects come from their declared functions and the two
/// console calls are calls to theirs.
#[test]
fn test_pingpongpan_xta_snapshot() {
    snapshot("pingpongpan");
}

/// A ring a Pancake file works is its loads and stores in the model
/// (`xta_backend/steps.rs`), one transition each: the copier's, whole.
#[test]
fn test_copier_pancake_xta_snapshot() {
    snapshot("copier-pancake");
}

/// Generate `demo/<demo>`'s model and compare it with
/// `tests/uppaal/<demo>/expected.xta` byte for byte (`UPDATE_EXPECTED=1`
/// refreshes the snapshot).
fn snapshot(demo: &str) {
    let expected = manifest_dir()
        .join("tests/uppaal")
        .join(demo)
        .join("expected.xta");
    let out = env::temp_dir().join(format!("fic-xta-{demo}.xta"));

    run_emit_xta(&manifest_dir().join("demo").join(demo), &out, false);
    let generated = fs::read_to_string(&out).expect("read generated model");

    if env::var_os("UPDATE_EXPECTED").is_some() {
        fs::create_dir_all(expected.parent().unwrap()).expect("create snapshot dir");
        fs::write(&expected, &generated).expect("write expected snapshot");
        eprintln!("UPDATE_EXPECTED=1 set — wrote {}", expected.display());
        return;
    }

    let want = fs::read_to_string(&expected)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", expected.display()));
    assert_eq!(
        generated, want,
        "XTA snapshot mismatch — set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );
}

/// `--pretty` writes the GUI's XML with every location and name placed;
/// checked by shape, not byte for byte.
#[test]
fn test_pingpongpan_pretty_places_every_location() {
    let out = env::temp_dir().join("fic-xta-pingpongpan-pretty.xml");
    run_emit_xta(&manifest_dir().join("demo/pingpongpan"), &out, true);
    let xml = fs::read_to_string(&out).expect("read pretty-printed model");
    let locations = xml.matches("<location id=").count();
    assert!(locations > 0, "{xml}");
    let placed = xml
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("<location id="))
        .filter(|l| l.contains(" x=\"") && l.contains(" y=\""))
        .count();
    assert_eq!(placed, locations, "every location carries x/y: {xml}");
    assert_eq!(xml.matches("<name x=\"").count(), locations);
    assert!(
        xml.contains("<nail x=\""),
        "the exit's back edge bends through a nail: {xml}"
    );
}

// ----- verifyta integration tests (env-gated) ----------------------------

/// Run verifyta on `model`/`query`, restricting to query index `i`
/// (`--query-index` is 0-indexed).
fn run_verifyta(model: &Path, query: &Path, query_index: u32) -> String {
    let bin = verifyta().expect("verifyta is available for this test");
    let output = Command::new(bin)
        .arg("--query-index")
        .arg(query_index.to_string())
        .arg(model.as_os_str())
        .arg(query.as_os_str())
        .output()
        .expect("failed to run verifyta");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Emit the model to a temp file; return it with the fixture's
/// user-authored query file (`demo/pingpong/spec/pingpong.q`).
fn emit_to_temp() -> (PathBuf, PathBuf) {
    let dir = source();
    let out = env::temp_dir().join("fic-xta-pingpong-verifyta.xta");
    run_emit_xta(&dir, &out, false);
    let q = dir.join("spec").join(format!("{DEMO}.q"));
    assert!(q.exists(), "expected query file at {}", q.display());
    (out, q)
}

/// The pretty-printed XML is the same model: verifyta proves the deadlock
/// property on it as on the text.
#[test]
fn test_pingpong_pretty_is_the_same_model() {
    if verifyta().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta pretty test");
        return;
    }
    let dir = source();
    let out = env::temp_dir().join("fic-xta-pingpong-pretty-verifyta.xml");
    run_emit_xta(&dir, &out, true);
    let q = dir.join("spec").join(format!("{DEMO}.q"));
    let report = run_verifyta(&out, &q, 0);
    assert!(
        report.contains("Formula is satisfied") && !report.contains("NOT satisfied"),
        "expected the deadlock property to hold on the pretty-printed model; got:\n{report}"
    );
}

#[test]
fn test_pingpong_deadlock_free_modulo_completion() {
    if verifyta().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta deadlock test");
        return;
    }
    let (xml, q) = emit_to_temp();
    // Query 0: `A[] (deadlock imply ping.rounds == ROUNDS)` — the only
    // reachable quiescent state is the completed rally.
    let out = run_verifyta(&xml, &q, 0);
    assert!(
        out.contains("Formula is satisfied") && !out.contains("NOT satisfied"),
        "expected the deadlock property to hold; got:\n{out}"
    );
}

#[test]
fn test_pingpong_rally_completes() {
    if verifyta().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta liveness test");
        return;
    }
    let (xml, q) = emit_to_temp();
    // Query 1: `E<> ping.rounds == ROUNDS` — the rally can run to completion.
    // This is the property the init→notified composition fixed.
    let out = run_verifyta(&xml, &q, 1);
    assert!(
        out.contains("Formula is satisfied") && !out.contains("NOT satisfied"),
        "expected the rally to complete; got:\n{out}"
    );
}

#[test]
fn test_pingpong_rally_always_completes() {
    if verifyta().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta liveness test");
        return;
    }
    let (xml, q) = emit_to_temp();
    // Query 4: `A<> ping.rounds == ROUNDS` — the rally finishes on every
    // path.
    let out = run_verifyta(&xml, &q, 4);
    assert!(
        out.contains("Formula is satisfied") && !out.contains("NOT satisfied"),
        "expected the rally to complete on every path; got:\n{out}"
    );
}

/// A protected procedure call enters the callee's `protected` and waits
/// for its answer: `tests/sync_call`'s model satisfies every query in its
/// `spec/sync_call.q`.
#[test]
fn test_sync_call_model_satisfies_its_queries() {
    let dir = manifest_dir().join("tests").join("sync_call");
    let out = env::temp_dir().join("fic-xta-sync-call.xta");
    run_emit_xta(&dir, &out, false);
    let Some(verifyta) = verifyta() else {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping the sync_call queries");
        return;
    };
    let model = fs::read_to_string(&out).expect("the model");
    let queries = fs::read_to_string(dir.join("spec").join("sync_call.q")).expect("the queries");
    let report = verify_in_verifyta(&verifyta, &model, &queries);
    assert_eq!(
        report.matches("Formula is satisfied").count(),
        4,
        "{report}"
    );
    assert!(!report.contains("NOT satisfied"), "{report}");
}
