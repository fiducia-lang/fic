//! Integration tests for the choice checks (Wf3): each test checks
//! a fixture under `tests/wellformed/` via the `fic` CLI. A finding is a
//! warning, so the run still succeeds.

mod common;

use std::path::Path;
use std::process::Command;

use common::fic_bin;

/// `fic --check` on `fixture`: whether it succeeded, and its stderr.
fn check(fixture: &str) -> (bool, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/wellformed")
        .join(fixture);
    let out = Command::new(fic_bin())
        .args([dir.to_str().unwrap(), "--check"])
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"));
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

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

#[test]
fn a_branch_with_no_event_warns_and_the_build_goes_on() {
    let (ok, stderr) = check("headless");
    assert!(ok, "a finding is a warning, not an error:\n{stderr}");
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(stderr.contains("starts with no event"), "{stderr}");
    assert!(stderr.contains("process `Pick`"), "{stderr}");
}
