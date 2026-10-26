//! Integration tests for name resolution in `rast`.
//!
//! Each test runs the `fic` CLI with `--check` on the one fixture,
//! `tests/resolve/faults`, which breaks every rule once, and inspects the
//! exit status and stderr for its rule, like `tests/declarations.rs`.

mod common;

use std::path::Path;
use std::process::Command;

use common::fic_bin;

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
    let out = check("tests/resolve/faults");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains(
            "sync channel 'call': sender 'p' (priority 200) must have strictly lower priority than receiver 'q' (priority 10)"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:8:"),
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
    let out = check("tests/resolve/faults");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains(
            "channel 'loop': sender and receiver are both 'p' — a channel connects two distinct protection domains"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:7:"),
        "points at the channel declaration:\n{stderr}"
    );
}

/// Every body fault is reported, each at its own use site, and the
/// check stops before the later passes.
#[test]
fn process_body_faults_are_all_reported() {
    let out = check("tests/resolve/faults");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");

    for expected in [
        "process 'Init': process 'Ghost' is not declared",
        "process 'Notified': event 'ghost' is not declared",
        "process 'Notified': event 'show' expects 1 carrier(s), found 0",
        "process 'Notified': process 'Reply' takes 1 argument(s), found 0",
        "process 'Notified': channel 'wire' is not declared",
        "event 'peek': dbg arguments must be free of side effects: 'log.next' is a call",
    ] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in:\n{stderr}"
        );
    }
    assert!(
        stderr.contains("p.fi:7:")
            && stderr.contains("p.fi:13:")
            && stderr.contains("p.fi:18:")
            && stderr.contains("p.fi:19:"),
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
    let out = check("tests/resolve/faults");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr
            .contains("protection domain 'q': IRQ 33 is already claimed by protection domain 'p'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("system.fis:5:"),
        "points at the later declaration:\n{stderr}"
    );
}

/// Every region rule a project breaks is reported, each at its claim, even
/// with a data layer to build first: the data layer's build checks only its
/// own rules, so a region error there hides none that needs the programs.
#[test]
fn every_region_fault_is_reported() {
    let out = check("tests/resolve/regions");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for (expected, at) in [
        (
            "memory region 'r1' backs channel(s) {\"k\", \"l\"} and is also explicitly mapped by PD(s) {\"a\"}",
            "a.fi:1:",
        ),
        (
            "memory region 'r1' backs more than one channel: {\"k\", \"l\"}",
            "system.fis:11:",
        ),
        (
            "memory region 'r2' backs channel(s) {\"p\"} and is also explicitly mapped by PD(s) {\"c\"}",
            "c.fi:1:",
        ),
    ] {
        assert!(stderr.contains(expected), "missing {expected:?} in:\n{stderr}");
        assert!(stderr.contains(at), "{expected:?} not at {at}:\n{stderr}");
    }
}
