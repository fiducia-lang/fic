//! Integration tests for WF2 acyclic-dependency checking.
//!
//! Each test compiles a fixture under `tests/welltyped/` via the `fic` CLI and
//! asserts whether the compilation warns of a WF2 cycle: a cycle is a warning, and
//! the compilation still succeeds.

mod common;

use std::path::Path;
use std::process::Command;

use common::fic_bin;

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

/// Compile `fixture` and require a WF2 warning, not an error.
fn assert_warns(fixture: &str) {
    let out = run(fixture);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected {fixture} to warn, not fail;\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("warning") && stderr.contains("WF2 violation"),
        "expected a WF2 warning in stderr:\n{stderr}"
    );
}

/// A bidirectional channel A <-> B is a 2-cycle: a warning.
#[test]
fn wf2_cycle_bidir_warns() {
    assert_warns("cycle-bidir");
}

/// A mixed sync+async 2-cycle is a warning (matches Lean WellTyped.lean example).
#[test]
fn wf2_cycle_mixed_warns() {
    assert_warns("cycle-mixed");
}

/// A 3-PD cycle A→B→C→A is a warning.
#[test]
fn wf2_cycle_three_warns() {
    assert_warns("cycle-three");
}

/// --allow-wf2-cycles skips the check: no WF2 warning.
#[test]
fn wf2_allow_flag_suppresses_cycle_warning() {
    let out = run_with_flag("cycle-bidir", "--allow-wf2-cycles");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr: {stderr}");
    assert!(
        !stderr.contains("WF2"),
        "expected no WF2 diagnostic with --allow-wf2-cycles;\nstderr: {stderr}"
    );
}
