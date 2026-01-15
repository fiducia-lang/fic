//! Tests for the winnow-based fis parser
//!
//! Tests are loaded from fixture files in tests/ui/

use fic::parser::{parse, Address, ChannelKind, Declaration, SecurityLabel};
use fic::parser::system::PageSize;
use std::fs;
use std::path::Path;

/// Helper to load a fixture file
fn load_tests(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("ui")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("Failed to load test {}: {}", name, e))
}

/// Helper to parse a fixture file
fn parse_test_file(name: &str) -> fic::parser::System {
    let content = load_tests(name);
    parse(&content).unwrap_or_else(|e| panic!("Failed to parse ftest {}: {}", name, e))
}

// ============================================================================
// Memory Region Tests
// ============================================================================

#[test]
fn test_memory_region_basic() {
    let system = parse_test_file("memory_region_basic.fis");
    assert_eq!(system.declarations.len(), 1);

    if let Declaration::MemoryRegion(mr) = &system.declarations[0] {
        assert_eq!(mr.name, "mr1");
        assert_eq!(mr.size, Address::from(0xa000));
        assert_eq!(mr.page_size, Some(PageSize::Small));
        assert_eq!(mr.security_label, SecurityLabel::Low);
    } else {
        panic!("Expected MemoryRegion declaration");
    }
}

#[test]
fn test_memory_region_high() {
    let system = parse_test_file("memory_region_high.fis");

    if let Declaration::MemoryRegion(mr) = &system.declarations[0] {
        assert_eq!(mr.name, "mr2");
        assert_eq!(mr.security_label, SecurityLabel::High);
        assert_eq!(mr.page_size, Some(PageSize::Large));
    } else {
        panic!("Expected MemoryRegion declaration");
    }
}

#[test]
fn test_memory_region_no_label() {
    let program = parse_test_file("memory_region_no_label.fis");

    if let Declaration::MemoryRegion(mr) = &program.declarations[0] {
        assert_eq!(mr.name, "mr3");
        assert_eq!(mr.security_label, SecurityLabel::Low);
        assert_eq!(mr.page_size, None);
    } else {
        panic!("Expected MemoryRegion declaration");
    }
}

#[test]
fn test_memory_region_with_phys_addr() {
    let program = parse_test_file("memory_region_with_phys_addr.fis");

    if let Declaration::MemoryRegion(mr) = &program.declarations[0] {
        assert_eq!(mr.phys_addr, Some(Address::from(0x40000000)));
    } else {
        panic!("Expected MemoryRegion declaration");
    }
}

// ============================================================================
// Protection Domain Tests
// ============================================================================

#[test]
fn test_protection_domain_basic() {
    let program = parse_test_file("protection_domain_basic.fis");

    if let Declaration::ProtectionDomain(pd) = &program.declarations[0] {
        assert_eq!(pd.name, "pd1");
        assert_eq!(pd.priority, 100);
        assert_eq!(pd.budget, None);
        assert_eq!(pd.period, None);
    } else {
        panic!("Expected ProtectionDomain declaration");
    }
}

#[test]
fn test_protection_domain_full() {
    let program = parse_test_file("protection_domain_full.fis");

    if let Declaration::ProtectionDomain(pd) = &program.declarations[0] {
        assert_eq!(pd.name, "pd2");
        assert_eq!(pd.priority, 150);
        assert_eq!(pd.irq, 0);
        assert_eq!(pd.budget, Some(1000));
        assert_eq!(pd.period, Some(100000));
    } else {
        panic!("Expected ProtectionDomain declaration");
    }
}

// ============================================================================
// Channel Tests
// ============================================================================

#[test]
fn test_channel_async_bi() {
    let program = parse_test_file("channel_async_bi.fis");

    assert_eq!(program.declarations.len(), 3);

    if let Declaration::Channel(ch) = &program.declarations[2] {
        assert_eq!(ch.kind, ChannelKind::AsyncBi);
        assert_eq!(ch.name, "ch1");
        assert_eq!(ch.pd_a, "pd1");
        assert_eq!(ch.pd_b, "pd2");
    } else {
        panic!("Expected Channel declaration");
    }
}

#[test]
fn test_channel_async_uni() {
    let program = parse_test_file("channel_async_uni.fis");

    if let Declaration::Channel(ch) = &program.declarations[2] {
        assert_eq!(ch.kind, ChannelKind::AsyncUni);
        assert_eq!(ch.name, "ch2");
    } else {
        panic!("Expected Channel declaration");
    }
}

#[test]
fn test_channel_sync() {
    let program = parse_test_file("channel_sync.fis");

    if let Declaration::Channel(ch) = &program.declarations[2] {
        assert_eq!(ch.kind, ChannelKind::SyncUni);
        assert_eq!(ch.name, "ch3");
    } else {
        panic!("Expected Channel declaration");
    }
}

// ============================================================================
// System Declaration Tests
// ============================================================================

#[test]
fn test_system_decl() {
    let program = parse_test_file("system_decl.fis");

    assert_eq!(program.declarations.len(), 4);

    if let Declaration::System(sys) = &program.declarations[3] {
        assert_eq!(sys.pds, vec!["pd1", "pd2", "pd3"]);
    } else {
        panic!("Expected System declaration");
    }
}

// ============================================================================
// Comments Tests
// ============================================================================

#[test]
fn test_comments() {
    let program = parse_test_file("comments.fis");
    // Should have 3 protection domains (comments ignored)
    assert_eq!(program.declarations.len(), 3);

    let pd_count = program
        .declarations
        .iter()
        .filter(|d| matches!(d, Declaration::ProtectionDomain(_)))
        .count();
    assert_eq!(pd_count, 3);
}

// ============================================================================
// Number Format Tests
// ============================================================================

#[test]
fn test_numbers() {
    let program = parse_test_file("numbers.fis");

    if let Declaration::MemoryRegion(mr) = &program.declarations[0] {
        assert_eq!(mr.size, Address::from(0x12000));
        assert_eq!(mr.page_size, Some(PageSize::Small));
    } else {
        panic!("Expected MemoryRegion declaration");
    }
}

// ============================================================================
// Full Program Tests
// ============================================================================

#[test]
fn test_full_program() {
    let program = parse_test_file("full_program.fis");

    // Count by type
    let mr_count = program
        .declarations
        .iter()
        .filter(|d| matches!(d, Declaration::MemoryRegion(_)))
        .count();
    let pd_count = program
        .declarations
        .iter()
        .filter(|d| matches!(d, Declaration::ProtectionDomain(_)))
        .count();
    let ch_count = program
        .declarations
        .iter()
        .filter(|d| matches!(d, Declaration::Channel(_)))
        .count();
    let sys_count = program
        .declarations
        .iter()
        .filter(|d| matches!(d, Declaration::System(_)))
        .count();

    assert_eq!(mr_count, 4, "Expected 4 memory regions");
    assert_eq!(pd_count, 3, "Expected 3 protection domains");
    assert_eq!(ch_count, 2, "Expected 2 channels");
    assert_eq!(sys_count, 1, "Expected 1 system declaration");
    assert_eq!(program.declarations.len(), 10);
}

// ============================================================================
// Parse All Fixtures Test
// ============================================================================

#[test]
fn test_all_ui_parse() {
    let ui_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("ui");

    let entries = fs::read_dir(&ui_dir).expect("Failed to read ui directory");

    for entry in entries {
        let entry = entry.expect("Failed to read directory entry");
        let path = entry.path();

        if path.extension().map_or(false, |ext| ext == "fis") {
            let filename = path.file_name().unwrap().to_str().unwrap();
            let content = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("Failed to read {}: {}", filename, e));

            let result = parse(&content);
            assert!(
                result.is_ok(),
                "Failed to parse {}: {:?}",
                filename,
                result.err()
            );

            let program = result.unwrap();
            assert!(
                !program.declarations.is_empty(),
                "No declarations in {}",
                filename
            );

            println!("✓ {} - {} declarations", filename, program.declarations.len());
        }
    }
}
