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

/// A clean project builds its typing context off the typed AST, which is
/// built after the resolved AST (names resolved, vaddrs laid out).
#[test]
fn typing_context_is_projected_from_the_typed_ast() {
    let out = check("tests/welltyped/acyclic");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "expected a clean check;\nstderr: {stderr}"
    );
    let step = |s: &str| {
        stderr
            .find(s)
            .unwrap_or_else(|| panic!("{s:?} not reported"))
    };
    let order = [
        step("Resolved names"),
        step("Resolved mapping vaddrs"),
        step("Built the typed AST"),
        step("Built typing context"),
    ];
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "order must be resolve → layout → typed AST → typing context:\n{stderr}"
    );
}
