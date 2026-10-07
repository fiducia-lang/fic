//! Integration tests for `--emit=xta`, exercised against the ping-pong demo
//! and its Pancake twin.
//!
//! Two layers:
//!
//! 1. **Snapshot test (always run):** generate the UPPAAL XTA model for
//!    `demo/pingpong/` via the CLI and assert byte-equality with the
//!    committed `tests/uppaal/pingpong/expected.xml`. Queries are
//!    user-authored (`demo/pingpong/pingpong.q`), not generated, so they
//!    have no snapshot. To regenerate after an intentional change:
//!
//!    ```text
//!    UPDATE_EXPECTED=1 cargo test test_pingpong_xta_snapshot
//!    ```
//!
//! 2. **`verifyta` tests (env-gated):** with a `verifyta` binary at
//!    `$VERIFYTA` or on `PATH` (what `fire` reads too), run it on the
//!    generated model + the fixture's user-authored query file and assert
//!    the expected verdict. Otherwise the tests are skipped (printing a
//!    notice).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

/// The demo the XTA tests run against.
const DEMO: &str = "pingpong";

/// Source directory (`demo/pingpong/`).
fn source() -> PathBuf {
    manifest_dir().join("demo").join(DEMO)
}

/// Run `fic <input> --emit=xta -o <out>` and return the captured stderr
/// (for diagnostics on failure). Asserts the exit status is success.
fn run_emit_xta(input: &Path, out_xml: &Path) -> String {
    let output = Command::new(fic_bin())
        .arg(input.as_os_str())
        .arg("--emit=xta")
        .arg("-o")
        .arg(out_xml.as_os_str())
        .output()
        .expect("failed to run fic");

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "fic --emit=xta failed: {stderr}");
    stderr
}

/// The C demo's contracts come from Frama-C, so its snapshot is the model
/// *with* them. Skipped when Frama-C is absent: without it the calls stay
/// opaque by design, and the difference would be a missing tool rather than
/// a regression.
#[test]
fn test_pingpong_xta_snapshot() {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with the fic-acsl plugin not found; the C demo's ACSL cannot be read");
        return;
    }
    snapshot(DEMO);
}

/// `frama-c` on `$FRAMAC` or `PATH`, with the `fic-acsl` plugin it needs:
/// the option is unknown to a Frama-C without it, and the snapshot has the
/// contracts in it.
fn frama_c_available() -> bool {
    let binary = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(binary);
    if let Ok(plugin) = env::var("FIC_ACSL_PLUGIN") {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The Pancake twin of the demo: the same model, except that `tally`'s and
/// `keep_playing`'s effects come from their declared functions and the two
/// console calls are calls to theirs.
#[test]
fn test_pingpongpan_xta_snapshot() {
    snapshot("pingpongpan");
}

/// Generate `demo/<demo>`'s model and compare it with
/// `tests/uppaal/<demo>/expected.xml` byte for byte (`UPDATE_EXPECTED=1`
/// refreshes the snapshot).
fn snapshot(demo: &str) {
    let exp_xml = manifest_dir()
        .join("tests/uppaal")
        .join(demo)
        .join("expected.xml");
    let out_xml = env::temp_dir().join(format!("fic-xta-{demo}.xml"));

    run_emit_xta(&manifest_dir().join("demo").join(demo), &out_xml);
    let gen_xml = fs::read_to_string(&out_xml).expect("read generated XML");

    if env::var_os("UPDATE_EXPECTED").is_some() {
        fs::create_dir_all(exp_xml.parent().unwrap()).expect("create snapshot dir");
        fs::write(&exp_xml, &gen_xml).expect("write expected XML snapshot");
        eprintln!("UPDATE_EXPECTED=1 set — wrote {}", exp_xml.display());
        return;
    }

    let want_xml = fs::read_to_string(&exp_xml)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", exp_xml.display()));
    assert_eq!(
        gen_xml, want_xml,
        "XTA XML snapshot mismatch — set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );
}

// ----- verifyta integration tests (env-gated) ----------------------------

/// The verifyta binary: `$VERIFYTA`, else `verifyta` on `PATH`. `None`
/// skips the verifyta tests.
fn verifyta_path() -> Option<PathBuf> {
    env::var_os("VERIFYTA")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| which::which("verifyta").ok())
}

/// Run verifyta on `model`/`query`, restricting to query index `i`
/// (`--query-index` is 0-indexed).
fn run_verifyta(model: &Path, query: &Path, query_index: u32) -> String {
    let bin = verifyta_path().expect("verifyta is available for this test");
    let output = Command::new(bin)
        .arg("--query-index")
        .arg(query_index.to_string())
        .arg(model.as_os_str())
        .arg(query.as_os_str())
        .output()
        .expect("failed to run verifyta");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Emit the model to a temp file; return it with the fixture's
/// user-authored query file (`demo/pingpong/pingpong.q`).
fn emit_to_temp() -> (PathBuf, PathBuf) {
    let dir = source();
    let xml_out = env::temp_dir().join("fic-xta-pingpong-verifyta.xml");
    run_emit_xta(&dir, &xml_out);
    let q = dir.join(format!("{DEMO}.q"));
    assert!(q.exists(), "expected query file at {}", q.display());
    (xml_out, q)
}

#[test]
fn test_pingpong_deadlock_free_modulo_completion() {
    if verifyta_path().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta deadlock test");
        return;
    }
    let (xml, q) = emit_to_temp();
    // Query 0: `A[] (deadlock imply ping.rounds == ROUNDS)` — the only
    // reachable quiescent state is the completed rally.
    let out = run_verifyta(&xml, &q, 0);
    assert!(
        out.contains("Formula is satisfied") && !out.contains("NOT satisfied"),
        "expected the deadlock property to hold; got:\n{out}"
    );
}

#[test]
fn test_pingpong_rally_completes() {
    if verifyta_path().is_none() {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping verifyta liveness test");
        return;
    }
    let (xml, q) = emit_to_temp();
    // Query 1: `E<> ping.rounds == ROUNDS` — the rally can run to completion.
    // This is the property the init→notified composition fixed.
    let out = run_verifyta(&xml, &q, 1);
    assert!(
        out.contains("Formula is satisfied") && !out.contains("NOT satisfied"),
        "expected the rally to complete; got:\n{out}"
    );
}
