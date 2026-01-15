//! Tests for the .fi parser
//!
//! Tests are loaded from fixture files in tests/ui/

use fic::parser::{parse_program, Import, SecurityLabel};
use fic::parser::system::Permission;
use std::fs;
use std::path::Path;

/// Helper to load a fixture file
fn load_test(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("ui")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("Failed to load test {}: {}", name, e))
}

/// Helper to parse a .fi fixture file
fn parse_test_file(name: &str) -> fic::parser::Program {
    let content = load_test(name);
    parse_program(&content).unwrap_or_else(|e| panic!("Failed to parse test {}: {}", name, e))
}

// ============================================================================
// Import Tests
// ============================================================================

#[test]
fn test_import_c_file() {
    let program = parse_test_file("import_c_file.fi");
    assert_eq!(program.imports.len(), 2);

    match &program.imports[0] {
        Import::CFile { path, alias } => {
            assert_eq!(path, "eth.c");
            assert_eq!(alias, "eth");
        }
        _ => panic!("Expected CFile import"),
    }

    match &program.imports[1] {
        Import::CFile { path, alias } => {
            assert_eq!(path, "uart.c");
            assert_eq!(alias, "uart");
        }
        _ => panic!("Expected CFile import"),
    }
}

#[test]
fn test_import_fis_file() {
    let program = parse_test_file("import_fis_file.fi");
    assert_eq!(program.imports.len(), 2);

    match &program.imports[0] {
        Import::FisFile { path } => {
            assert_eq!(path, "datadiode.fis");
        }
        _ => panic!("Expected FisFile import"),
    }

    match &program.imports[1] {
        Import::FisFile { path } => {
            assert_eq!(path, "system.fis");
        }
        _ => panic!("Expected FisFile import"),
    }
}

// ============================================================================
// Mapping Tests
// ============================================================================

#[test]
fn test_mapping_basic() {
    let program = parse_test_file("mapping_basic.fi");
    assert_eq!(program.mappings.len(), 3);

    assert_eq!(program.mappings[0].name, "ring_buffer");
    assert_eq!(program.mappings[0].mem_region, "ring_buffer_region");
    assert_eq!(program.mappings[0].perms, Permission::RW);
    assert_eq!(program.mappings[0].cached, None);

    assert_eq!(program.mappings[1].name, "packet_buffer");
    assert_eq!(program.mappings[1].cached, Some(false));

    assert_eq!(program.mappings[2].name, "eth_register");
    assert_eq!(program.mappings[2].cached, Some(true));
}

#[test]
fn test_mapping_security_labels() {
    let program = parse_test_file("mapping_security_labels.fi");
    assert_eq!(program.mappings.len(), 3);

    assert_eq!(program.mappings[0].name, "secret_data");
    assert_eq!(program.mappings[0].security_label, SecurityLabel::High);

    assert_eq!(program.mappings[1].name, "public_data");
    assert_eq!(program.mappings[1].security_label, SecurityLabel::Low);

    assert_eq!(program.mappings[2].name, "default_data");
    assert_eq!(program.mappings[2].security_label, SecurityLabel::Low); // default
}

#[test]
fn test_mapping_permissions() {
    let program = parse_test_file("mapping_permissions.fi");
    assert_eq!(program.mappings.len(), 5);

    assert_eq!(program.mappings[0].perms, Permission::R);
    assert_eq!(program.mappings[1].perms, Permission::RW);
    assert_eq!(program.mappings[2].perms, Permission::RW);
    assert_eq!(program.mappings[3].perms, Permission::RX);
    assert_eq!(program.mappings[4].perms, Permission::RWX);
}

// ============================================================================
// Full Program Tests
// ============================================================================

#[test]
fn test_full_program() {
    let program = parse_test_file("full_program.fi");

    // Check imports
    assert_eq!(program.imports.len(), 2);
    match &program.imports[0] {
        Import::CFile { path, alias } => {
            assert_eq!(path, "eth.c");
            assert_eq!(alias, "eth");
        }
        _ => panic!("Expected CFile import"),
    }
    match &program.imports[1] {
        Import::FisFile { path } => {
            assert_eq!(path, "datadiode.fis");
        }
        _ => panic!("Expected FisFile import"),
    }

    // Check mappings
    assert_eq!(program.mappings.len(), 4);
    assert_eq!(program.mappings[0].name, "ring_buffer");
    assert_eq!(program.mappings[3].name, "secure_config");
    assert_eq!(program.mappings[3].security_label, SecurityLabel::High);
}

#[test]
fn test_comments() {
    let program = parse_test_file("comments.fi");
    assert_eq!(program.imports.len(), 1);
    assert_eq!(program.mappings.len(), 1);
}
