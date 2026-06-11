//! Integration tests for WF2 acyclic-dependency checking.
//!
//! Each test compiles a fixture under `tests/welltyped/` via the `fic` CLI and
//! asserts whether the compilation succeeds or fails with a WF2 diagnostic.

use std::path::Path;
use std::process::Command;

fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

fn run_with_args(fixture: &str, extra: &[&str]) -> std::process::Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/welltyped")
        .join(fixture);
    Command::new(fic_bin())
        .args([dir.to_str().unwrap(), "--check"])
        .args(extra)
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"))
}

fn run(fixture: &str) -> std::process::Output {
    run_with_args(fixture, &[])
}

fn run_with_flag(fixture: &str, flag: &str) -> std::process::Output {
    run_with_args(fixture, &[flag])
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

/// Symmetric 3-philosopher dining: circular dependency Phil0→Fork1→Phil1→Fork2→Phil2→Fork0→Phil0.
#[test]
fn wf2_philosophers_three_fails() {
    let out = run("phil-three");
    assert!(
        !out.status.success(),
        "expected phil-three to fail WF2 but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("WF2") || stderr.contains("cycle"),
        "expected cycle diagnostic in stderr:\n{stderr}"
    );
    // All six PDs should be named in the error output.
    for pd in ["Phil0", "Fork0", "Phil1", "Fork1", "Phil2", "Fork2"] {
        assert!(
            stderr.contains(pd),
            "expected '{pd}' in diagnostic:\n{stderr}"
        );
    }
}

/// --allow-wf2-cycles suppresses the philosophers cycle; UPPAAL can verify deadlock-freedom.
#[test]
fn wf2_philosophers_allow_flag_suppresses() {
    let out = run_with_flag("phil-three", "--allow-wf2-cycles");
    assert!(
        out.status.success(),
        "expected --allow-wf2-cycles to suppress phil-three WF2 error;\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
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
