//! Integration tests for `--emit=xta`.
//!
//! Two layers:
//!
//! 1. **Snapshot tests (always run):** generate the UPPAAL XTA model for each
//!    philosophers variant via the CLI and assert byte-equality with
//!    the committed `tests/uppaal/<variant>/expected.{xml,q}` files.
//!    To regenerate after an intentional change, set
//!    `UPDATE_EXPECTED=1`:
//!
//!    ```text
//!    UPDATE_EXPECTED=1 cargo test test_philosophers_xta_snapshot
//!    ```
//!
//! 2. **`verifyta` tests (env-gated):** if the `FIC_VERIFYTA` env var
//!    points at a `verifyta` binary, the tests run it on the generated
//!    model + query file and assert the expected verdict. Otherwise the
//!    tests are skipped (printing a notice).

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

/// Source directory for a philosophers variant (`demo/<variant>/`).
fn source(variant: &str) -> PathBuf {
    manifest_dir().join("demo").join(variant)
}

/// Snapshot directory for a philosophers variant (`tests/uppaal/<variant>/`).
/// Contains only `expected.xml` and `expected.q` — no source files.
fn snapshot_dir(variant: &str) -> PathBuf {
    manifest_dir().join("tests/uppaal").join(variant)
}

/// Run `fic <input> --emit=xta -o <out>` and return the captured
/// stderr (for diagnostics on failure). Asserts the exit status is
/// success.
fn run_emit_xta(input: &Path, out_xml: &Path) -> String {
    let output = Command::new(fic_bin())
        .arg(input.as_os_str())
        .arg("--emit=xta")
        .arg("-o")
        .arg(out_xml.as_os_str())
        .output()
        .expect("failed to run fic");

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "fic --emit=xta failed: {stderr}"
    );
    stderr
}

/// Common snapshot harness for one philosophers variant.
///
/// Sources live under `demo/<variant>/`; committed snapshots live under
/// `tests/uppaal/<variant>/expected.{xml,q}`. We run `fic --emit=xta`
/// against the demo directory and assert byte-equality with the snapshots.
fn snapshot_check(variant: &str) {
    let src = source(variant);
    let snap = snapshot_dir(variant);
    let exp_xml = snap.join("expected.xml");
    let exp_q = snap.join("expected.q");
    let out_xml = env::temp_dir().join(format!("fic-xta-{variant}.xml"));
    let out_q = out_xml.with_extension("q");

    run_emit_xta(&src, &out_xml);
    let gen_xml = fs::read_to_string(&out_xml).expect("read generated XML");
    let gen_q = fs::read_to_string(&out_q).expect("read generated query file");

    if env::var_os("UPDATE_EXPECTED").is_some() {
        fs::write(&exp_xml, &gen_xml).expect("write expected XML snapshot");
        fs::write(&exp_q, &gen_q).expect("write expected query snapshot");
        eprintln!(
            "UPDATE_EXPECTED=1 set — wrote new snapshots to {} and {}",
            exp_xml.display(),
            exp_q.display(),
        );
        return;
    }

    let want_xml = fs::read_to_string(&exp_xml)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", exp_xml.display()));
    assert_eq!(
        gen_xml, want_xml,
        "XTA XML snapshot mismatch for {variant} — \
         set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );

    let want_q = fs::read_to_string(&exp_q)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", exp_q.display()));
    assert_eq!(
        gen_q, want_q,
        "XTA query snapshot mismatch for {variant} — \
         set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );
}

#[test]
fn test_philosophers_xta_snapshot() {
    snapshot_check("philosophers");
}

#[test]
fn test_philosophers_asymmetric_xta_snapshot() {
    snapshot_check("philosophers-asymmetric");
}

// ----- verifyta integration tests (env-gated) ----------------------------

/// Locate the verifyta binary, if available. Set `FIC_VERIFYTA` to the
/// absolute path (or just to `verifyta` if it's on `$PATH`). Returns
/// `None` when unset, in which case the verifyta tests are skipped.
fn verifyta_path() -> Option<PathBuf> {
    let raw = env::var_os("FIC_VERIFYTA")?;
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        assert!(
            p.exists(),
            "FIC_VERIFYTA points at {} which does not exist",
            p.display()
        );
        Some(p)
    } else {
        // Trust the PATH lookup.
        Some(p)
    }
}

/// Run verifyta on `model`/`query`. If `query_index` is `Some(i)`,
/// pass `--query-index i` so only that one query runs — useful when
/// the .q file contains a mix of queries (e.g. the fairness checks
/// that fail by design alongside the deadlock check that's the actual
/// test target).
fn run_verifyta(model: &Path, query: &Path, query_index: Option<u32>) -> std::process::Output {
    let bin = verifyta_path().expect("FIC_VERIFYTA must be set for this test");
    let mut cmd = Command::new(bin);
    if let Some(i) = query_index {
        cmd.arg("--query-index").arg(i.to_string());
    }
    cmd.arg(model.as_os_str())
        .arg(query.as_os_str())
        .output()
        .expect("failed to run verifyta")
}

fn emit_to_temp(variant: &str) -> (PathBuf, PathBuf) {
    let dir = source(variant);
    let xml_out = env::temp_dir().join(format!("fic-xta-{variant}-verifyta.xml"));
    run_emit_xta(&dir, &xml_out);
    let q_out = xml_out.with_extension("q");
    assert!(
        q_out.exists(),
        "expected sibling query file at {}",
        q_out.display()
    );
    (xml_out, q_out)
}

#[test]
fn test_symmetric_philosophers_deadlocks_under_verifyta() {
    if verifyta_path().is_none() {
        eprintln!("FIC_VERIFYTA unset — skipping verifyta deadlock test");
        return;
    }
    let (xml, q) = emit_to_temp("philosophers");
    // Query index 0 is the deadlock-freedom check (`A[] not deadlock`).
    // verifyta's --query-index is 0-indexed.
    let output = run_verifyta(&xml, &q, Some(0));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("NOT satisfied"),
        "expected `A[] not deadlock` to fail on symmetric philosophers; got:\n{combined}"
    );
}

#[test]
fn test_asymmetric_philosophers_deadlock_free_under_verifyta() {
    if verifyta_path().is_none() {
        eprintln!("FIC_VERIFYTA unset — skipping verifyta deadlock-free test");
        return;
    }
    let (xml, q) = emit_to_temp("philosophers-asymmetric");
    let output = run_verifyta(&xml, &q, Some(0));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("Formula is satisfied") && !combined.contains("NOT satisfied"),
        "expected `A[] not deadlock` to hold on asymmetric philosophers; got:\n{combined}"
    );
}

#[test]
fn test_fairness_query_fails_under_pure_uppaal_semantics() {
    if verifyta_path().is_none() {
        eprintln!("FIC_VERIFYTA unset — skipping fairness gap test");
        return;
    }
    // Per-PD fairness "leads to" properties live at index 7 onwards
    // in the emitted .q for philosophers (deadlock at 0, six per-PD
    // reachability at 1..=6, six per-PD fairness at 7..=12). They're
    // expected to fail by construction: UPPAAL has no built-in
    // fairness, so any run that starves one philosopher (e.g. all
    // others advance forever while phil0 never gets scheduled) is
    // admitted. We assert this failure so a future addition of
    // explicit fairness annotations (or a scheduler model) lights up
    // as a test change.
    let (xml, q) = emit_to_temp("philosophers-asymmetric");
    let output = run_verifyta(&xml, &q, Some(7));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("NOT satisfied"),
        "expected the first fairness query to fail under pure UPPAAL semantics; got:\n{combined}"
    );
}
