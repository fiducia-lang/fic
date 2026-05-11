//! Integration tests for `--emit=uppaal`.
//!
//! Two layers:
//!
//! 1. **Snapshot tests (always run):** generate the UPPAAL XML for each
//!    philosophers variant via the CLI and assert byte-equality with the
//!    committed `tests/uppaal/*.expected.xml` files. To regenerate the
//!    snapshots after an intentional change, set `UPDATE_EXPECTED=1`:
//!
//!    ```text
//!    UPDATE_EXPECTED=1 cargo test test_philosophers_uppaal_snapshot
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

/// Run `fic <demo_dir> --emit=uppaal -o <out>` and return the
/// captured stderr (for diagnostics on failure). Asserts the exit
/// status is success.
fn run_emit_uppaal(demo: &Path, out_xml: &Path) -> String {
    let output = Command::new(fic_bin())
        .arg(demo.as_os_str())
        .arg("--emit=uppaal")
        .arg("-o")
        .arg(out_xml.as_os_str())
        .output()
        .expect("failed to run fic");

    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "fic --emit=uppaal failed: {stderr}"
    );
    stderr
}

/// Common snapshot harness for one philosophers variant. Asserts the
/// generated `.xml` *and* its sibling `.q` query file are byte-equal
/// to committed snapshots under `tests/uppaal/`.
fn snapshot_check(demo_subdir: &str, expected_xml: &str, expected_q: &str) {
    let demo = manifest_dir().join("demo").join(demo_subdir);
    let exp_xml = manifest_dir().join("tests/uppaal").join(expected_xml);
    let exp_q = manifest_dir().join("tests/uppaal").join(expected_q);
    let out_xml = env::temp_dir().join(format!("fic-uppaal-{demo_subdir}.xml"));
    let out_q = out_xml.with_extension("q");

    run_emit_uppaal(&demo, &out_xml);
    let gen_xml = fs::read_to_string(&out_xml).expect("read generated XML");
    let gen_q = fs::read_to_string(&out_q).expect("read generated query file");

    if env::var_os("UPDATE_EXPECTED").is_some() {
        fs::write(&exp_xml, &gen_xml).expect("write expected XML snapshot");
        fs::write(&exp_q, &gen_q).expect("write expected query snapshot");
        eprintln!(
            "UPDATE_EXPECTED=1 set — wrote new snapshots to {} and {}",
            exp_xml.display(),
            exp_q.display()
        );
        return;
    }

    let want_xml = fs::read_to_string(&exp_xml)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", exp_xml.display()));
    assert_eq!(
        gen_xml, want_xml,
        "XML snapshot mismatch for {demo_subdir} — \
         set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );

    let want_q = fs::read_to_string(&exp_q)
        .unwrap_or_else(|err| panic!("read expected {}: {err}", exp_q.display()));
    assert_eq!(
        gen_q, want_q,
        "query snapshot mismatch for {demo_subdir} — \
         set UPDATE_EXPECTED=1 to refresh after intentional changes"
    );
}

#[test]
fn test_philosophers_uppaal_snapshot() {
    snapshot_check(
        "philosophers",
        "philosophers.expected.xml",
        "philosophers.expected.q",
    );
}

#[test]
fn test_philosophers_asymmetric_uppaal_snapshot() {
    snapshot_check(
        "philosophers-asymmetric",
        "philosophers-asymmetric.expected.xml",
        "philosophers-asymmetric.expected.q",
    );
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

fn run_verifyta(model: &Path, query: &Path) -> std::process::Output {
    let bin = verifyta_path().expect("FIC_VERIFYTA must be set for this test");
    Command::new(bin)
        .arg(model.as_os_str())
        .arg(query.as_os_str())
        .output()
        .expect("failed to run verifyta")
}

fn emit_to_temp(demo_subdir: &str) -> (PathBuf, PathBuf) {
    let demo = manifest_dir().join("demo").join(demo_subdir);
    let xml_out = env::temp_dir().join(format!("fic-uppaal-{demo_subdir}-verifyta.xml"));
    run_emit_uppaal(&demo, &xml_out);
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
    let output = run_verifyta(&xml, &q);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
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
    let output = run_verifyta(&xml, &q);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");
    assert!(
        combined.contains("Formula is satisfied"),
        "expected `A[] not deadlock` to hold on asymmetric philosophers; got:\n{combined}"
    );
}
