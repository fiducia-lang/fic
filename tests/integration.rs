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
        json["system"]["protection_domains"].is_array(),
        "Missing 'system.protection_domains' array in AST JSON"
    );
    assert!(
        json["system"]["channels"].is_array(),
        "Missing 'system.channels' array in AST JSON"
    );
    assert!(
        json["programs"].is_array(),
        "Missing 'programs' array in AST JSON"
    );
    let programs = json["programs"].as_array().unwrap();
    assert!(!programs.is_empty(), "programs array is empty");

    // Each PD's parsed program carries an `events` array (possibly empty).
    // Events are *optional* in `.fi` files; the datadiode fixture is set up
    // so both paths are exercised — `dd` and `eth_outer` declare events,
    // while `eth_inner` and `simulate` declare none.
    let mut events_by_pd = std::collections::HashMap::<String, usize>::new();
    for entry in programs {
        let pd_name = entry["pd_name"].as_str().expect("pd_name must be a string");
        let events = entry["program"]["events"]
            .as_array()
            .unwrap_or_else(|| panic!("program[{pd_name}].events must be an array"));
        events_by_pd.insert(pd_name.to_string(), events.len());
    }
    let total_events: usize = events_by_pd.values().sum();
    assert!(
        total_events > 0,
        "expected at least one Event declaration across all PDs (events_by_pd: {events_by_pd:?})"
    );
    assert!(
        events_by_pd.values().any(|&n| n == 0),
        "expected at least one PD with no events (events are optional); events_by_pd: {events_by_pd:?}"
    );

    // dd has the `forward` event; eth_outer has `send_frame` (with a carrier).
    let dd_events = events_by_pd
        .get("dd")
        .copied()
        .expect("dd PD missing from programs");
    assert!(
        dd_events >= 1,
        "expected dd to declare at least one Event, got {dd_events}"
    );

    let dd_program = programs
        .iter()
        .find(|p| p["pd_name"].as_str() == Some("dd"))
        .expect("dd PD missing from programs");
    let dd_event_names: Vec<&str> = dd_program["program"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert!(
        dd_event_names.contains(&"forward"),
        "expected dd to declare `forward` event; got {dd_event_names:?}"
    );

    let eth_outer = programs
        .iter()
        .find(|p| p["pd_name"].as_str() == Some("eth_outer"))
        .expect("eth_outer PD missing from programs");
    let send_frame = eth_outer["program"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"].as_str() == Some("send_frame"))
        .expect("expected eth_outer to declare `send_frame` event");
    let carriers = send_frame["carriers"]
        .as_array()
        .expect("send_frame.carriers must be an array");
    assert_eq!(
        carriers.len(),
        1,
        "send_frame should carry one parameter; got {carriers:?}"
    );
}

/// Integration test: --emit=img runs the full pipeline through the lower pass
///
/// Currently only verifies the pipeline succeeds (parse → validate → typecheck → lower).
/// File output is not yet implemented (see issue #74).
///
/// Marked `#[ignore]` because the `--emit=img` path invokes the AArch64
/// cross-compiler via the `GCC` / `LD` env vars (see CONTRIBUTING.md);
/// CI doesn't install that toolchain. Run locally with
/// `cargo test -- --include-ignored test_emit_img`.
#[test]
#[ignore = "requires GCC/LD cross-compiler env vars (CONTRIBUTING.md); not installed in CI"]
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

/// Integration test: --emit=sdf produces a valid SDF XML file
#[test]
fn test_emit_sdf_xml() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");
    let out = std::env::temp_dir().join("datadiode_test.system");

    let output = Command::new(bin)
        .args([
            dir.to_str().unwrap(),
            "--emit",
            "sdf",
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic --emit=sdf exited with error: {}",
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
