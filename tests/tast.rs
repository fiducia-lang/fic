//! Integration tests for the typed AST's declaration checks.
//!
//! Each test runs the `fic` CLI with `--check` on a fixture and inspects
//! the exit status and stderr, like `tests/declarations.rs`.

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

/// Every const and struct fault is reported, each at its declaration, and
/// the typed AST is not built.
#[test]
fn const_and_struct_faults_are_all_reported() {
    let out = check("tests/tast/const-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for (expected, line) in [
        (
            "constant 'BIG': value 300 is out of range for uint8 (0..=255)",
            3,
        ),
        ("constant 'A': 'B' is not a declared constant", 4),
        (
            "struct 'Row': field 'n' has type 'int' with no fixed size",
            6,
        ),
    ] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("system.fis:{line}:")),
            "{expected:?} not at line {line}:\n{stderr}"
        );
    }
    assert!(!stderr.contains("Built the typed AST"), "{stderr}");
}

/// A process variable whose type does not lower is the typed AST's own
/// report: the declaration-level passes before it pass.
#[test]
fn a_process_variable_that_does_not_type_is_reported() {
    let out = check("tests/tast/local-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr
            .contains("process 'P', parameter 'k': array length 'NOPE' is a bool, not an integer"),
        "{stderr}"
    );
    assert!(
        stderr.contains("a.fi:3:"),
        "points at the parameter:\n{stderr}"
    );
    assert!(stderr.contains("Built typing context"), "{stderr}");
    assert!(!stderr.contains("Built the typed AST"), "{stderr}");
}
