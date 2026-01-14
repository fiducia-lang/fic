// Build script for ANTLR parser generation
//
// This script can regenerate the Rust parser from ANTLR grammar files if:
// 1. Java is installed
// 2. An ANTLR jar with Rust support is present
// 3. Parser files don't exist OR FORCE_ANTLR_REGEN is set
//
// Otherwise, it uses the pre-generated parser files checked into git.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/parser/Lexer.g4");
    println!("cargo:rerun-if-changed=src/parser/Fiducia.g4");

    // Check if parser files already exist
    let parser_dir = Path::new("src/parser");
    let parser_files = [
        "lexer.rs",
        "fiducia.rs",
        "fiducialistener.rs",
        "fiduciavisitor.rs",
    ];

    let all_exist = parser_files.iter().all(|f| parser_dir.join(f).exists());

    // Only regenerate if files are missing or explicitly forced
    // cargo:rerun-if-changed already detects when .g4 files change
    let force_regen = env::var("FORCE_ANTLR_REGEN").is_ok();

    if all_exist && !force_regen {
        println!("cargo:warning=Using existing parser files from src/parser/");
        return;
    }

    // Regeneration needed
    if !all_exist {
        println!("cargo:warning=Parser files not found in src/parser/");
        println!("cargo:warning=Attempting to regenerate...");
    } else if force_regen {
        println!("cargo:warning=Forced regeneration (FORCE_ANTLR_REGEN=1)");
    }

    // Check if Java is available
    if !check_java() {
        if all_exist {
            println!("cargo:warning=Java not found, using existing parser files.");
            return;
        }
        eprintln!("\n!!! ERROR: Parser generation requires Java !!!");
        eprintln!("Parser files are missing and Java is not installed.");
        eprintln!("\nPlease either:");
        eprintln!("  1. Clone the repository with parser files included");
        eprintln!("  2. Install Java to generate parser files");
        eprintln!("\nJava installation:");
        eprintln!("  - macOS: brew install openjdk");
        eprintln!("  - Ubuntu/Debian: sudo apt install default-jdk\n");
        panic!("Cannot build without parser files or Java");
    }

    let antlr_jar = env::var("ANTLR4RS_JAR_PATH").expect("Fail to find antlr4rs jar file");

    // Generate both Lexer and Parser together (required for tokenVocab to work)
    println!("cargo:warning=Generating Lexer and Parser from *.g4 files");
    let status = Command::new("java")
        .current_dir("src/parser") // Run from src/parser directory
        .args(&[
            "-jar",
            antlr_jar.as_str(),
            "-Dlanguage=Rust",
            "-visitor",
            "-listener",
            "Lexer.g4", // Now relative to src/parser
            "Fiducia.g4",
        ])
        .status()
        .expect("Failed to execute ANTLR");

    if !status.success() {
        panic!("ANTLR failed to generate parser");
    }

    // Fix the Lexer trait naming conflict in lexer.rs
    let lexer_path = Path::new("src/parser/lexer.rs");
    if lexer_path.exists() {
        let content = fs::read_to_string(lexer_path).unwrap();
        let fixed_content = content.replace(
            "use antlr4rust::lexer::{BaseLexer, Lexer, LexerRecog};",
            "use antlr4rust::lexer::{BaseLexer, Lexer as LexerTrait, LexerRecog};",
        );
        fs::write(lexer_path, fixed_content).expect("Failed to fix lexer.rs");
    }

    // Remove buggy base files (have incorrect lowercase method names)
    // Keep the main listener and visitor traits which have correct method names
    println!("cargo:warning=Removing buggy baselistener and basevisitor files");
    let buggy_files = [
        "src/parser/fiduciabaselistener.rs",
        "src/parser/fiduciabasevisitor.rs",
    ];
    for file in &buggy_files {
        let path = Path::new(file);
        if path.exists() {
            fs::remove_file(path).ok();
        }
    }

    // Create or update mod.rs
    let mod_path = Path::new("src/parser/mod.rs");
    let mod_content = r#"// Generated parser modules from ANTLR4
// Do not edit these files directly - they are auto-generated from grammar files

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod lexer;

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod fiducia;

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod fiducialistener;

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod fiduciavisitor;

// Re-export commonly used types
// Export lexer types with renamed Lexer to avoid conflict
pub use lexer::Lexer as FiduciaLexer;
pub use fiducia::Fiducia as FiduciaParser;
pub use fiducia::*;
pub use fiducialistener::*;
pub use fiduciavisitor::*;
"#;
    fs::write(mod_path, mod_content).expect("Failed to create mod.rs");

    println!("cargo:warning=Parser generation complete!");
}

fn check_java() -> bool {
    Command::new("java")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}