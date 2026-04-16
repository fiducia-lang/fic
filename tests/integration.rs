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

// ── echo_server demo tests ────────────────────────────────────────────────────

/// Integration test: compile the echo_server demo through parse → validate → typecheck
#[test]
fn test_echo_server_compile() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/echo_server");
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

/// Integration test: --emit=ir on echo_server produces a valid SDF XML with 7 PDs and 8 channels
#[test]
fn test_echo_server_emit_ir() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/echo_server");
    let bin = env!("CARGO_BIN_EXE_fic");
    let out = std::env::temp_dir().join("echo_server_test.system");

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

    // Root SDF structure
    assert!(xml.contains("<system>"), "Missing <system> root element");
    assert!(
        xml.contains("<protection_domain"),
        "Missing <protection_domain>"
    );
    assert!(xml.contains("<memory_region"), "Missing <memory_region>");
    assert!(xml.contains("<channel>"), "Missing <channel>");

    // All 7 protection domains
    for pd in &[
        "driver", "virt_rx", "virt_tx", "copy0", "copy1", "client0", "client1",
    ] {
        assert!(
            xml.contains(&format!("name=\"{pd}\"")),
            "Missing protection domain: {pd}"
        );
    }

    // 8 bidirectional channels (each appears as one <channel> element)
    let channel_count = xml.matches("<channel>").count();
    assert_eq!(channel_count, 8, "Expected 8 channels");

    // Key memory regions from each path
    assert!(
        xml.contains("\"rx_free_drv\""),
        "Missing rx_free_drv region"
    );
    assert!(
        xml.contains("\"shared_dma_rx_drv\""),
        "Missing shared_dma_rx_drv region"
    );
    assert!(xml.contains("\"eth_mmio\""), "Missing eth_mmio region");

    // Clean up
    let _ = std::fs::remove_file(&out);
}

/// Integration test: --emit=img on echo_server succeeds (or exits gracefully without MICROKIT_SDK)
#[test]
fn test_echo_server_emit_img() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/echo_server");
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
            "echo_server_test.img",
        ])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic --emit=img exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// ── datadiode IR test ─────────────────────────────────────────────────────────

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
