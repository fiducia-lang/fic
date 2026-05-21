//! Integration tests for WF2 acyclic-dependency checking.
//!
//! Each test compiles a fixture under `tests/welltyped/` via the `fic` CLI and
//! asserts whether the compilation succeeds or fails with a WF2 diagnostic.

use std::path::Path;
use std::process::Command;

fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

fn run(fixture: &str) -> std::process::Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/welltyped")
        .join(fixture);
    Command::new(fic_bin())
        .arg(dir.to_str().unwrap())
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"))
}

fn run_with_flag(fixture: &str, flag: &str) -> std::process::Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/welltyped")
        .join(fixture);
    Command::new(fic_bin())
        .arg(dir.to_str().unwrap())
        .arg(flag)
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"))
}

/// A linear A→B→C chain is acyclic and should compile cleanly.
#[test]
fn wf2_acyclic_passes() {
    let out = run("acyclic");
    assert!(
        out.status.success(),
        "expected acyclic fixture to pass WF2;\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("acyclicity"),
        "expected WF2 pass message in stderr:\n{stderr}"
    );
}

/// A bidirectional channel A <-> B is a 2-cycle and must be rejected.
#[test]
fn wf2_cycle_bidir_fails() {
    let out = run("cycle-bidir");
    assert!(
        !out.status.success(),
        "expected cycle-bidir to fail WF2 but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("WF2") || stderr.contains("cycle"),
        "expected cycle diagnostic in stderr:\n{stderr}"
    );
}

/// A mixed sync+async 2-cycle must be rejected (matches Lean WellTyped.lean example).
#[test]
fn wf2_cycle_mixed_fails() {
    let out = run("cycle-mixed");
    assert!(
        !out.status.success(),
        "expected cycle-mixed to fail WF2 but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("WF2") || stderr.contains("cycle"),
        "expected cycle diagnostic in stderr:\n{stderr}"
    );
}

/// --allow-wf2-cycles suppresses the WF2 error and the run succeeds.
#[test]
fn wf2_allow_flag_suppresses_cycle_error() {
    let out = run_with_flag("cycle-bidir", "--allow-wf2-cycles");
    assert!(
        out.status.success(),
        "expected --allow-wf2-cycles to suppress WF2 error;\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("WF2"),
        "expected no WF2 diagnostic with --allow-wf2-cycles;\nstderr: {stderr}"
    );
}

/// A 3-PD cycle A→B→C→A must be rejected.
#[test]
fn wf2_cycle_three_fails() {
    let out = run("cycle-three");
    assert!(
        !out.status.success(),
        "expected cycle-three to fail WF2 but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("WF2") || stderr.contains("cycle"),
        "expected cycle diagnostic in stderr:\n{stderr}"
    );
}
