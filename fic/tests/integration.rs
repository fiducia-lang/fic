//! Integration tests for Fiducia parsers
//!
//! These tests verify the entire parsing pipeline works correctly
//! by parsing all fixture files in tests/ui/

use fic::parser::{parse_system, parse_program};
use fic::project::parse_project;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Integration test: Parse all .fi fixtures and verify they parse successfully
#[test]
fn test_all_fi_fixtures_parse() {
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");

    let entries = fs::read_dir(&ui_dir).expect("Failed to read ui directory");

    for entry in entries {
        let entry = entry.expect("Failed to read directory entry");
        let path = entry.path();

        if path.extension().map_or(false, |ext| ext == "fi") {
            let filename = path.file_name().unwrap().to_str().unwrap();
            let content = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("Failed to read {}: {}", filename, e));

            let result = parse_program(&content);
            assert!(
                result.is_ok(),
                "Failed to parse {}: {}",
                filename,
                result
                    .err()
                    .unwrap()
                    .iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            );

            let program = result.unwrap();
            let total_items = program.imports.len() + program.mappings.len();
            assert!(total_items > 0, "No imports or mappings in {}", filename);

            println!(
                "✓ {} - {} imports, {} mappings",
                filename,
                program.imports.len(),
                program.mappings.len()
            );
        }
    }
}

/// Integration test: Parse a project directory into a unified Project AST
#[test]
fn test_project_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datadiode");
    let project = parse_project(&dir).unwrap_or_else(|errors| {
        panic!(
            "Failed to parse project: {}",
            errors
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        );
    });

    // System should have declarations
    assert!(
        !project.system.declarations.is_empty(),
        "System has no declarations"
    );

    // Should have 3 PD programs (dd.fi, eth_inner.fi, eth_outer.fi)
    assert_eq!(project.programs.len(), 3, "Expected 3 PD programs");

    let pd_names: Vec<&str> = project
        .programs
        .iter()
        .map(|p| p.pd_name.as_str())
        .collect();
    assert!(pd_names.contains(&"dd"), "Missing PD 'dd'");
    assert!(pd_names.contains(&"eth_inner"), "Missing PD 'eth_inner'");
    assert!(pd_names.contains(&"eth_outer"), "Missing PD 'eth_outer'");

    for pd in &project.programs {
        let total = pd.program.imports.len() + pd.program.mappings.len();
        assert!(total > 0, "PD '{}' has no imports or mappings", pd.pd_name);
        println!(
            "✓ PD {} - {} imports, {} mappings",
            pd.pd_name,
            pd.program.imports.len(),
            pd.program.mappings.len()
        );
    }
}

/// Integration test: Parse all .fis fixtures and verify they parse successfully
#[test]
fn test_all_fis_fixtures_parse() {
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");

    let entries = fs::read_dir(&ui_dir).expect("Failed to read ui directory");

    for entry in entries {
        let entry = entry.expect("Failed to read directory entry");
        let path = entry.path();

        if path.extension().map_or(false, |ext| ext == "fis") {
            let filename = path.file_name().unwrap().to_str().unwrap();
            let content = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("Failed to read {}: {}", filename, e));

            let result = parse_system(&content);
            assert!(
                result.is_ok(),
                "Failed to parse {}: {}",
                filename,
                result
                    .err()
                    .unwrap()
                    .iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            );

            let system = result.unwrap();
            assert!(
                !system.declarations.is_empty(),
                "No declarations in {}",
                filename
            );

            println!(
                "✓ {} - {} declarations",
                filename,
                system.declarations.len()
            );
        }
    }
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
