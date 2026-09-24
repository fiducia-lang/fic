//! Integration tests for the name-resolution pass (`pass::resolve`) —
//! channel declaration checks (#352) and the process-body and IRQ checks
//! from #321.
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

/// Every process-body fault is reported, each at its own use site, and the
/// check stops before the later passes.
#[test]
fn process_body_faults_are_all_reported() {
    let out = check("tests/resolve/body-refs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");

    for expected in [
        "process 'Init': variable 'count' is already declared in this program",
        "process 'Init': process 'Ghost' is not declared",
        "process 'Notified': event 'ghost' is not declared",
        "process 'Notified': event 'show' expects 1 carrier(s), found 0",
        "process 'Notified': process 'Reply' takes 1 argument(s), found 0",
        "process 'Notified': channel 'wire' is not declared",
    ] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in:\n{stderr}"
        );
    }
    assert!(
        stderr.contains("p.fi:12:") && stderr.contains("p.fi:18:") && stderr.contains("p.fi:19:"),
        "diagnostics point at the use sites:\n{stderr}"
    );
    assert!(
        !stderr.contains("Resolved names"),
        "resolve must not report success:\n{stderr}"
    );
}

/// A hardware interrupt claimed by two protection domains is reported at
/// the later claim.
#[test]
fn duplicate_irq_is_rejected() {
    let out = check("tests/resolve/irq-dup");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains(
            "protection domain 'eth_dup': IRQ 33 is already claimed by protection domain 'eth'"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:4:"),
        "points at the later declaration:\n{stderr}"
    );
}
