//! Integration tests requiring external dependencies (compiled `fic` binary).
//!
//! CLI tests invoke `fic` via `CARGO_BIN_EXE_fic`. Tests that require
//! `MICROKIT_SDK` and an unfinished feature (e.g. `--emit=img`) are marked
//! `#[ignore]`; CI downloads the SDK automatically for all other tests.
//!
//! Lower-pass tests live in `src/lower.rs` and run with `MICROKIT_SDK` set.
//!
//! Pure parser/validator logic lives in unit tests inside the respective
//! source modules (`parser/program.rs`, `parser/system.rs`, etc.).

use std::path::Path;
use std::process::Command;

/// Integration test: compile a project directory via the CLI
#[test]
fn test_project_compile() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");

    let output = Command::new(bin)
        .arg(dir.to_str().unwrap())
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Parsed"), "Missing parse stage message");
    assert!(
        stderr.contains("Validated"),
        "Missing validate stage message"
    );
    assert!(
        stderr.contains("Type-checked"),
        "Missing typecheck stage message"
    );
}

/// Integration test: --emit=ast on a project directory produces valid JSON
#[test]
fn test_emit_ast_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");

    let output = Command::new(bin)
        .args([dir.to_str().unwrap(), "--emit", "ast"])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("Output is not valid JSON");

    assert!(
        json["system"]["declarations"].is_array(),
        "Missing 'system.declarations' array in AST JSON"
    );
    assert!(
        json["programs"].is_array(),
        "Missing 'programs' array in AST JSON"
    );
    assert!(
        !json["programs"].as_array().unwrap().is_empty(),
        "programs array is empty"
    );
}

/// Integration test: --emit=img runs the full pipeline through the lower pass
///
/// Currently only verifies the pipeline succeeds (parse → validate → typecheck → lower).
/// File output is not yet implemented (see issue #74).
#[test]
fn test_emit_img() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");

    let output = Command::new(bin)
        .args([
            dir.to_str().unwrap(),
            "--emit",
            "img",
            "--board",
            "qemu_virt_aarch64",
            "--build-profile",
            "debug",
            "--output",
            "test.img",
        ])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic --emit=img exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Integration test: --emit=uppaal on echo_server produces a valid UPPAAL XML file
#[test]
fn test_emit_uppaal_xml() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/echo_server");
    let bin = env!("CARGO_BIN_EXE_fic");
    let out = std::env::temp_dir().join("echo_server_test.xml");

    let output = Command::new(bin)
        .args([
            dir.to_str().unwrap(),
            "--emit",
            "uppaal",
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic --emit=uppaal exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(out.exists(), "output .xml file was not created");

    let xml = std::fs::read_to_string(&out).expect("Failed to read output file");

    // UPPAAL XML root element
    assert!(xml.contains("<nta>"), "Missing <nta> root element");
    assert!(xml.contains("</nta>"), "Missing </nta> closing tag");

    // Global declarations with sDDF protocol variables
    assert!(xml.contains("<declaration>"), "Missing global declaration");
    assert!(
        xml.contains("A[] not deadlock"),
        "Missing deadlock-freedom query"
    );

    // One template per PD (7 PDs + 1 HwStub for driver's IRQ)
    let template_count = xml.matches("<template>").count();
    assert_eq!(template_count, 8, "Expected 8 templates (7 PDs + HwStub)");

    // Five-state protocol for each PD
    assert!(xml.contains(">Idle<"), "Missing Idle state");
    assert!(xml.contains(">Processing<"), "Missing Processing state");
    assert!(xml.contains(">Notify<"), "Missing Notify state");
    assert!(xml.contains(">Register<"), "Missing Register state");
    assert!(xml.contains(">DoubleCheck<"), "Missing DoubleCheck state");

    // Key channel variables from echo_server topology
    assert!(
        xml.contains("ring_driver_virt_rx"),
        "Missing driver→virt_rx ring variable"
    );
    assert!(
        xml.contains("want_virt_rx_from_driver"),
        "Missing want_notify flag for virt_rx"
    );

    // Clean up
    let _ = std::fs::remove_file(&out);
}

/// Integration test: --emit=ir produces a valid SDF XML file
#[test]
fn test_emit_ir_xml() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");
    let out = std::env::temp_dir().join("datadiode_test.system");

    let output = Command::new(bin)
        .args([
            dir.to_str().unwrap(),
            "--emit",
            "ir",
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic --emit=ir exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(out.exists(), "output .system file was not created");

    let xml = std::fs::read_to_string(&out).expect("Failed to read output file");
    assert!(xml.contains("<system>"), "Missing <system> root element");
    assert!(
        xml.contains("<protection_domain"),
        "Missing <protection_domain>"
    );
    assert!(xml.contains("<memory_region"), "Missing <memory_region>");
    assert!(xml.contains("<channel>"), "Missing <channel>");

    // Clean up
    let _ = std::fs::remove_file(&out);
}
