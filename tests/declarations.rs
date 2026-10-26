//! Integration tests for top-level declarations: duplicates, shadowing and
//! imports.
//!
//! Each test runs the `fic` CLI with `--check` on a fixture and inspects
//! the exit status and stderr, like `tests/welltyped.rs`.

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

/// Every system name declared twice is reported, once each, at the later
/// declaration, and the build stops before any program is resolved.
#[test]
fn system_duplicates_are_all_reported() {
    let out = check("tests/declarations/duplicates-system");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected duplicates to fail the check"
    );
    for expected in [
        "memory region 'buf' declared more than once",
        "channel 'link' declared more than once",
    ] {
        assert!(
            stderr.contains(expected),
            "missing `{expected}` in:\n{stderr}"
        );
    }
    assert_eq!(
        stderr.matches("declared more than once").count(),
        2,
        "one diagnostic per duplicate:\n{stderr}"
    );
    assert!(
        !stderr.contains("Built the resolved AST"),
        "duplicates must stop the resolved AST:\n{stderr}"
    );
    // Each diagnostic points at the second declaration's line.
    for line in [4, 10] {
        let needle = format!("system.fis:{line}:");
        assert!(stderr.contains(&needle), "missing `{needle}` in:\n{stderr}");
    }
}

/// Every program name declared twice is reported, once each, at the later
/// declaration, and the resolved AST is not built.
#[test]
fn program_duplicates_are_all_reported() {
    let out = check("tests/declarations/duplicates-program");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected duplicates to fail the check"
    );
    for expected in [
        "variable 'counter' declared more than once",
        "event 'tick' declared more than once",
        "process 'Notified' declared more than once",
    ] {
        assert!(
            stderr.contains(expected),
            "missing `{expected}` in:\n{stderr}"
        );
    }
    assert_eq!(
        stderr.matches("declared more than once").count(),
        3,
        "one diagnostic per duplicate:\n{stderr}"
    );
    assert!(
        !stderr.contains("Built the resolved AST"),
        "duplicates must stop the resolved AST:\n{stderr}"
    );
    for (file, line) in [
        ("a.fi", 4), // second `counter`
        ("a.fi", 7), // second `evt tick`
        ("b.fi", 8), // second `proc Notified`
    ] {
        let needle = format!("{file}:{line}:");
        assert!(stderr.contains(&needle), "missing `{needle}` in:\n{stderr}");
    }
}

/// Duplicate structs and constants fail the data layer, typed before any
/// import is read: each is reported, and nothing is resolved after it.
#[test]
fn struct_and_const_duplicates_fail_the_data_layer() {
    let out = check("tests/declarations/duplicates-data");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for expected in [
        "struct 'Slot' declared more than once",
        "constant 'N' declared more than once",
    ] {
        assert!(
            stderr.contains(expected),
            "missing `{expected}` in:\n{stderr}"
        );
    }
    assert_eq!(
        stderr.matches("declared more than once").count(),
        2,
        "{stderr}"
    );
    assert!(
        !stderr.contains("Parsed 1 system"),
        "the data layer fails before the imports load:\n{stderr}"
    );
}

/// A duplicate mapping is reported, and the resolved AST is not built.
#[test]
fn mapping_duplicates_are_reported() {
    let out = check("tests/declarations/duplicates-local");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("mapping 'm' declared more than once"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("Built the resolved AST"),
        "duplicates must stop the resolved AST:\n{stderr}"
    );
}

// ── Imports and foreign functions ────────────────────────────────────────

/// Foreign code may not use Microkit: an inlined `.c` calling a debug
/// call, a header whose paired `.c` includes `microkit.h`, and Pancake
/// calling `@microkit_dbg_putc` are each rejected in that file, at the use.
#[test]
fn foreign_code_may_not_use_microkit() {
    for (fixture, at) in [
        ("tests/declarations/microkit-c", "c/drv.c"),
        ("tests/declarations/microkit-header", "c/drv.c"),
        ("tests/declarations/microkit-pnk", "drv.pnk"),
        ("tests/declarations/microkit-pnk-shim", "drv.c"),
    ] {
        let out = check(fixture);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{fixture}: expected the check to fail"
        );
        assert!(
            stderr.contains("foreign code may not use Microkit"),
            "{fixture}: {stderr}"
        );
        assert!(
            stderr.contains(at),
            "{fixture}: missing `{at}` in:\n{stderr}"
        );
    }
}

/// A call through an undeclared alias, and a call to a function the imported
/// header does not declare, are both reported at the call; the header's
/// `static` helper is not exported and the good call passes.
#[test]
fn unknown_alias_and_unknown_foreign_function_are_reported() {
    let out = check("tests/declarations/imports-bad");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("event 'bad_alias': import alias 'log' is not declared"),
        "{stderr}"
    );
    assert!(
        stderr.contains("event 'bad_fn': foreign function 'out.println' is not declared"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("out.print'"),
        "the declared call must pass:\n{stderr}"
    );
    assert!(
        stderr.contains("p.fi:7:"),
        "unknown function points at its call:\n{stderr}"
    );
    assert!(
        stderr.contains("p.fi:8:"),
        "unknown alias points at its call:\n{stderr}"
    );
}

/// A Pancake import is read without any toolchain: a call to an `export
/// fun` passes and a call to an undeclared name is reported at the call.
#[test]
fn unknown_pancake_export_is_reported() {
    let out = check("tests/declarations/imports-pnk");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("event 'bad_fn': foreign function 'io.nope' is not declared"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("io.tally'"),
        "the exported call must pass:\n{stderr}"
    );
    assert!(stderr.contains("p.fi:7:"), "points at the call:\n{stderr}");
}

/// The same alias imported twice is reported, and the resolved AST is not
/// built.
#[test]
fn duplicate_import_alias_is_reported() {
    let out = check("tests/declarations/imports-dup");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("import alias 'io' declared more than once"),
        "{stderr}"
    );
    assert!(
        stderr.contains("p.fi:3:"),
        "points at the second import:\n{stderr}"
    );
    assert!(!stderr.contains("Built the resolved AST"), "{stderr}");
}

/// An import naming a file that does not exist is reported at the import,
/// before any pass runs.
#[test]
fn missing_imported_file_is_reported_at_the_import() {
    let out = check("tests/declarations/imports-missing");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    assert!(
        stderr.contains("import \"c/nope.h\": cannot read the file"),
        "{stderr}"
    );
    assert!(
        stderr.contains("p.fi:2:"),
        "points at the import:\n{stderr}"
    );
    assert!(!stderr.contains("Resolved names"), "{stderr}");
}
