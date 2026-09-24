//! Integration tests for the symbol-table pass.
//!
//! Each test runs the `fic` CLI with `--check` on a fixture and inspects
//! the exit status and stderr, like `tests/welltyped.rs`.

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

/// A clean project builds its symbol table and carries on to the later
/// passes.
#[test]
fn symbol_table_is_built_before_the_other_passes() {
    let out = check("tests/welltyped/acyclic");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected a clean check;\nstderr: {stderr}"
    );
    let built = stderr
        .find("Built symbol table")
        .expect("symbol table step reported");
    let resolved = stderr
        .find("Resolved names")
        .expect("resolve step reported");
    assert!(
        built < resolved,
        "symbol table must precede resolve:\n{stderr}"
    );
}

/// Every duplicated top-level name — system and program kinds alike — is
/// reported, once each, at the later declaration, and the check fails
/// before name resolution runs.
#[test]
fn duplicate_declarations_are_all_reported() {
    let out = check("tests/symtab/duplicates");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected duplicates to fail the check"
    );

    for expected in [
        "memory region 'buf' declared more than once",
        "protection domain 'a' declared more than once",
        "channel 'link' declared more than once",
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
        6,
        "one diagnostic per duplicate:\n{stderr}"
    );
    assert!(
        !stderr.contains("Resolved names"),
        "resolve must not run after the declare phase fails:\n{stderr}"
    );

    // Each diagnostic points at the second declaration's line.
    for (file, line) in [
        ("system.fis", 4),  // second `MemoryRegion buf`
        ("system.fis", 7),  // second `ProtectionDomain a`
        ("system.fis", 11), // second `Chan link`
        ("a.fi", 4),        // second `counter`
        ("a.fi", 7),        // second `evt tick`
        ("a.fi", 14),       // second `proc Notified`
    ] {
        let needle = format!("{file}:{line}:");
        assert!(stderr.contains(&needle), "missing `{needle}` in:\n{stderr}");
    }
}

/// The kinds whose duplicate checks used to live in other passes — structs,
/// constants, mappings — and the local-struct shadowing rule are the symbol
/// table's diagnostics too.
#[test]
fn struct_const_mapping_duplicates_and_shadowing_are_reported() {
    let out = check("tests/symtab/duplicates-data");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the check to fail");
    for expected in [
        "struct 'Slot' declared more than once",
        "constant 'N' declared more than once",
        "mapping 'm' declared more than once",
        "struct 'Packet' shadows the system struct of the same name",
    ] {
        assert!(
            stderr.contains(expected),
            "missing `{expected}` in:\n{stderr}"
        );
    }
    assert_eq!(
        stderr.matches("declared more than once").count(),
        3,
        "{stderr}"
    );
    assert!(
        !stderr.contains("Resolved names"),
        "resolve must not run after the declare phase fails:\n{stderr}"
    );
}
