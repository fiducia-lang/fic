//! Integration tests for the typed AST's checks: declarations,
//! expressions and process bodies.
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
        ("struct 'Row': field 'n': 'int' has no fixed size", 6),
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

/// A process variable whose type does not lower is the typed AST's
/// report, right after the resolved AST.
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
    assert!(stderr.contains("Built the resolved AST"), "{stderr}");
    assert!(!stderr.contains("Built the typed AST"), "{stderr}");
}

/// Every expression fault is reported, each at its own line, after the
/// declarations typed.
#[test]
fn expression_faults_are_all_reported() {
    let out = check("tests/tast/expr-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for (expected, line) in [
        (
            "event 'wide': assignment to 'n': value 300 is out of range for uint8",
            5,
        ),
        (
            "event 'mixed': assignment to 'b': expected 'int64', found 'bool'",
            6,
        ),
        (
            "event 'neg': assignment to 'n': '-' is not defined on unsigned type 'uint8'",
            7,
        ),
        (
            "event 'field': assignment to 'n': struct 'Slot' has no field 'nope'",
            8,
        ),
        (
            "event 'cast': assignment to 'n': cannot cast a value of type 'Slot'",
            9,
        ),
        (
            "event 'target': assignment to 'b': cannot cast to 'bool'",
            10,
        ),
    ] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("a.fi:{line}:")),
            "{expected:?} not at line {line}:\n{stderr}"
        );
    }
}

/// Every process fault is reported, each at its own line: a guard that is
/// not a bool, a send of the wrong payload, a channel used against its
/// direction (from both ends: a.fi receives on its send end, b.fi sends on
/// its receive end), and a channel the program is not an endpoint of.
#[test]
fn process_faults_are_all_reported() {
    let out = check("tests/tast/body-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for (expected, line) in [
        ("process 'Guard': guard: expected 'bool', found 'int64'", 7),
        (
            "process 'Payload': send on 'uni': expected 'Slot', found 'int64'",
            8,
        ),
        (
            "process 'Backwards': channel 'uni': 'a' is its sender and may not receive",
            9,
        ),
        (
            "process 'Stranger': channel 'far' does not connect protection domain 'a'",
            10,
        ),
    ] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?} in:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("a.fi:{line}:")),
            "{expected:?} not at line {line}:\n{stderr}"
        );
    }
    let other_end = "process 'Wrong': channel 'uni': 'b' is its receiver and may not send";
    assert!(
        stderr.contains(other_end),
        "missing {other_end:?} in:\n{stderr}"
    );
    assert!(stderr.contains("b.fi:3:"), "not at b.fi:3:\n{stderr}");
}

/// A `dbg` argument is an integer or a bool.
#[test]
fn a_dbg_argument_that_is_neither_an_integer_nor_a_bool_is_reported() {
    let out = check("tests/tast/dbg-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("event 'show': dbg: expected an integer or a bool, found 'Pair'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("p.fi:4:"),
        "points at the argument:\n{stderr}"
    );
}
