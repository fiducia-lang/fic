//! Integration tests for the name-resolution pass (`pass::resolve`).
//!
//! Each test runs the `fic` CLI with `--check` on a fixture and inspects
//! the exit status and stderr, like `tests/symtab.rs`.

use std::path::Path;
use std::process::Command;

fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

fn check(fixture: &str) -> std::process::Output {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture);
    Command::new(fic_bin())
        .args([dir.to_str().unwrap(), "--check"])
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"))
}

/// A sync channel running high-to-low priority is rejected at the sender.
#[test]
fn sync_channel_high_to_low_is_rejected() {
    let out = check("tests/resolve/sync-priority");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains(
            "sync channel 'call': sender 'hi' (priority 200) must have strictly lower priority than receiver 'lo' (priority 10)"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:6:"),
        "points at the channel declaration:\n{stderr}"
    );
    assert!(
        !stderr.contains("Resolved names"),
        "resolve must not report success:\n{stderr}"
    );
}

/// A channel from a PD to itself is rejected at the receiver.
#[test]
fn self_loop_channel_is_rejected() {
    let out = check("tests/resolve/self-loop");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains(
            "channel 'loop': sender and receiver are both 'a' — a channel connects two distinct protection domains"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:5:"),
        "points at the channel declaration:\n{stderr}"
    );
}
