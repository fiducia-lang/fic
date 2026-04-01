//! Integration tests for Fiducia parsers
//!
//! These tests verify the entire parsing pipeline works correctly
//! by parsing all fixture files in tests/ui/

use fic::parser::{parse_program, parse_system};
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

// ── Lower pass integration tests (require MICROKIT_SDK) ──────────────────────

use fic::{
    config::init_config,
    lower::lower,
    parser::ast::{Fiducia, PdProgram},
    validate::validate,
};

fn init() -> microkit_tool::sel4::Config {
    init_config(&"qemu_virt_aarch64".to_string(), &"debug".to_string()).unwrap()
}

#[test]
#[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
fn test_lower_memory_region() {
    let config = init();
    let system = parse_system("Low MemoryRegion mr1(0x1000);").unwrap();
    let fiducia = Fiducia {
        system,
        programs: Vec::new(),
    };
    let sdf = lower(&config, &fiducia);

    assert_eq!(sdf.memory_regions.len(), 1);
    assert_eq!(sdf.memory_regions[0].name, "mr1");
    assert_eq!(sdf.memory_regions[0].page_count, 1);
}

#[test]
#[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
fn test_lower_protection_domain() {
    let config = init();
    let system = parse_system("ProtectionDomain pd1(100, 32, 1000, 100000);").unwrap();
    let fiducia = Fiducia {
        system,
        programs: Vec::new(),
    };
    let sdf = lower(&config, &fiducia);

    assert_eq!(sdf.protection_domains.len(), 1);
    assert_eq!(sdf.protection_domains[0].name, "pd1");
    assert_eq!(sdf.protection_domains[0].priority, 100);
    assert_eq!(sdf.protection_domains[0].budget, 1000);
    assert_eq!(sdf.protection_domains[0].period, 100000);
}

#[test]
#[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
fn test_lower_channel() {
    let config = init();
    let system = parse_system(
        "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nChan ch1 = pd1 <-> pd2;",
    )
    .unwrap();
    let fiducia = Fiducia {
        system,
        programs: Vec::new(),
    };
    let sdf = lower(&config, &fiducia);

    assert_eq!(sdf.protection_domains.len(), 2);
    assert_eq!(sdf.channels.len(), 1);
    assert_eq!(sdf.channels[0].end_a.pd, 0);
    assert_eq!(sdf.channels[0].end_b.pd, 1);
}

#[test]
#[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
fn test_lower_sync_channel() {
    let config = init();
    let system = parse_system(
        "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nSync Chan ch1 = pd1 --> pd2;",
    )
    .unwrap();
    let fiducia = Fiducia {
        system,
        programs: Vec::new(),
    };
    let sdf = lower(&config, &fiducia);

    assert_eq!(sdf.channels.len(), 1);
    assert!(sdf.channels[0].end_a.pp, "Sync channel should have pp=true");
    assert!(sdf.channels[0].end_b.pp, "Sync channel should have pp=true");
}

#[test]
#[ignore = "requires MICROKIT_SDK; run with: MICROKIT_SDK=/path cargo test -- --include-ignored"]
fn test_lower_memory_mapping() {
    let config = init();
    let mut system =
        parse_system("ProtectionDomain pd1(100, 32, 1000, 100000);\nLow MemoryRegion mr1(0x1000);")
            .unwrap();
    let pd_program = parse_program(r#"Low Mapping buffer(mr1, "rw", false);"#).unwrap();
    let mut programs = vec![PdProgram {
        pd_name: "pd1".to_string(),
        program: pd_program,
    }];
    let _ = validate(&system, &mut programs);
    let fiducia = Fiducia { system, programs };
    let sdf = lower(&config, &fiducia);

    assert_eq!(sdf.protection_domains[0].maps.len(), 1);
    assert_eq!(sdf.protection_domains[0].maps[0].mr, "mr1");
    assert!(!sdf.protection_domains[0].maps[0].cached);
    assert_eq!(sdf.protection_domains[0].maps[0].perms, 0b11);
}
