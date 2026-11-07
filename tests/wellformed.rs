//! Integration tests for the well-formedness checks (`wfcheck`): each test
//! checks a fixture under `tests/wellformed/` via the `fic` CLI. A finding is
//! a warning, so the run still succeeds.

mod common;

use std::path::Path;
use std::process::Command;

use common::fic_bin;

/// `fic --check <extra>` on `fixture`: whether it succeeded, and its stderr.
fn check_with(fixture: &str, extra: &[&str]) -> (bool, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/wellformed")
        .join(fixture);
    let out = Command::new(fic_bin())
        .args([dir.to_str().unwrap(), "--check"])
        .args(extra)
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"));
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn check(fixture: &str) -> (bool, String) {
    check_with(fixture, &[])
}

// ── The choice partition (Wf3) ──────────────────────────────────────

#[test]
fn a_partition_passes_without_a_warning() {
    let (ok, stderr) = check("clean");
    assert!(ok, "{stderr}");
    assert!(stderr.contains("choice partition"), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
}

#[test]
fn overlapping_branches_warn_and_the_build_goes_on() {
    let (ok, stderr) = check("bad");
    assert!(ok, "a finding is a warning, not an error:\n{stderr}");
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(stderr.contains("can both be enabled"), "{stderr}");
    assert!(stderr.contains("process `Pick`"), "{stderr}");
}


// ── The channel dependency graph (Wf2) ──────────────────────────────

/// A linear A→B→C chain is acyclic and compiles cleanly.
#[test]
fn wf2_acyclic_passes() {
    let (ok, stderr) = check("acyclic");
    assert!(ok, "expected the acyclic fixture to pass WF2:\n{stderr}");
    assert!(
        stderr.contains("acyclicity"),
        "expected the WF2 pass message:\n{stderr}"
    );
}

/// `fixture` warns of a WF2 cycle, and the run succeeds.
fn assert_warns(fixture: &str) {
    let (ok, stderr) = check(fixture);
    assert!(ok, "expected {fixture} to warn, not fail:\n{stderr}");
    assert!(
        stderr.contains("warning") && stderr.contains("WF2 violation"),
        "expected a WF2 warning:\n{stderr}"
    );
}

/// A bidirectional channel A <-> B is a 2-cycle: a warning.
#[test]
fn wf2_cycle_bidir_warns() {
    assert_warns("cycle-bidir");
}

/// A mixed sync+async 2-cycle is a warning (`WellFormed.lean`'s example).
#[test]
fn wf2_cycle_mixed_warns() {
    assert_warns("cycle-mixed");
}

/// A 3-PD cycle A→B→C→A is a warning.
#[test]
fn wf2_cycle_three_warns() {
    assert_warns("cycle-three");
}

/// `--allow-wf2-cycles` skips the check: no WF2 warning.
#[test]
fn wf2_allow_flag_suppresses_cycle_warning() {
    let (ok, stderr) = check_with("cycle-bidir", &["--allow-wf2-cycles"]);
    assert!(ok, "{stderr}");
    assert!(
        !stderr.contains("WF2"),
        "expected no WF2 diagnostic with --allow-wf2-cycles:\n{stderr}"
    );
}
