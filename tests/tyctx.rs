//! Integration tests for the typing-context pass (`pass::tyctx`).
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

/// A clean project builds its typing context after the resolved AST, whose
/// build resolves names and lays out the vaddrs.
#[test]
fn typing_context_is_built_after_resolution_and_layout() {
    let out = check("tests/welltyped/acyclic");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected a clean check;\nstderr: {stderr}"
    );
    let resolved = stderr.find("Resolved names").expect("resolve step");
    let typed = stderr
        .find("Built typing context")
        .expect("typing-context step reported");
    let layout = stderr.find("Resolved mapping vaddrs").expect("layout step");
    assert!(
        resolved < layout && layout < typed,
        "order must be resolve → layout → typing context:\n{stderr}"
    );
}
