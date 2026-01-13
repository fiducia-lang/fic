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
    println!("cargo:rerun-if-changed=grammar/Lexer.g4");
    println!("cargo:rerun-if-changed=grammar/Fiducia.g4");

    // Check if parser files already exist
    let parser_dir = Path::new("src/parser");
    let parser_files = [
        "lexer.rs",
        "fiducia.rs",
        "fiducialistener.rs",
        "fiduciabaselistener.rs",
    ];

    let all_exist = parser_files
        .iter()
        .all(|f| parser_dir.join(f).exists());

    // If parser files exist and regeneration is not forced, skip
    if all_exist && env::var("FORCE_ANTLR_REGEN").is_err() {
        println!("cargo:warning=Using existing parser files from src/parser/");
        return;
    }

    // Only attempt generation if forced or files missing
    if !all_exist {
        println!("cargo:warning=Parser files not found in src/parser/");
        println!("cargo:warning=Attempting to regenerate...");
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

    // Find ANTLR jar
    let antlr_jar = find_antlr_jar();
    if antlr_jar.is_none() {
        if all_exist {
            println!("cargo:warning=ANTLR jar not found, using existing parser files.");
            return;
        }
        eprintln!("\n!!! ERROR: ANTLR jar with Rust support not found !!!");
        eprintln!("\nThe ANTLR jar is required to generate parser files.");
        eprintln!("NOTE: The standard ANTLR 4.13.2 does NOT support Rust.");
        eprintln!("      You need a custom-built version from antlr4rust.");
        eprintln!("\nTo build the ANTLR jar:");
        eprintln!("  1. Clone antlr4rust: git clone https://github.com/antlr4rust/antlr4.git");
        eprintln!("  2. Checkout v0.5.0: cd antlr4 && git checkout v0.5.0");
        eprintln!("  3. Build tool: mvn clean package -DskipTests");
        eprintln!("  4. Copy jar to project: cp tool/target/antlr4-*-complete.jar <fic>/antlr4-rust.jar\n");
        panic!("Cannot build without ANTLR jar or existing parser files");
    }

    let antlr_jar = antlr_jar.unwrap();
    println!("cargo:warning=Using ANTLR jar: {}", antlr_jar.display());

    // Create output directory
    fs::create_dir_all("src/parser").expect("Failed to create src/parser directory");
    fs::create_dir_all("grammar").expect("Failed to create grammar directory");

    // Generate both Lexer and Parser together (required for tokenVocab to work)
    println!("cargo:warning=Generating Lexer and Parser from grammar files");
    let status = Command::new("java")
        .args(&[
            "-jar",
            antlr_jar.to_str().unwrap(),
            "-Dlanguage=Rust",
            "-visitor",
            "-listener",
            "grammar/Lexer.g4",
            "grammar/Fiducia.g4",
        ])
        .status()
        .expect("Failed to execute ANTLR");

    if !status.success() {
        panic!("ANTLR failed to generate parser");
    }

    // Move generated files from grammar/ to src/parser/
    println!("cargo:warning=Moving generated files to src/parser/");
    for entry in fs::read_dir("grammar").unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if let Some(ext) = path.extension() {
            if ext == "rs" || ext == "interp" || ext == "tokens" {
                let file_name = path.file_name().unwrap();
                let dest = Path::new("src/parser").join(file_name);
                fs::copy(&path, &dest).expect(&format!("Failed to move {:?}", path));
            }
        }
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

    // Create mod.rs if it doesn't exist
    let mod_path = Path::new("src/parser/mod.rs");
    if !mod_path.exists() {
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
pub mod fiduciabaselistener;

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod fiduciavisitor;

#[allow(nonstandard_style)]
#[allow(unused)]
pub mod fiduciabasevisitor;

// Re-export commonly used types
// Export lexer types with renamed Lexer to avoid conflict
pub use lexer::Lexer as FiduciaLexer;
pub use fiducia::Fiducia as FiduciaParser;
pub use fiducia::*;
pub use fiducialistener::*;
pub use fiduciabaselistener::*;
pub use fiduciavisitor::*;
pub use fiduciabasevisitor::*;
"#;
        fs::write(mod_path, mod_content).expect("Failed to create mod.rs");
    }

    println!("cargo:warning=Parser generation complete!");
}

fn check_java() -> bool {
    Command::new("java")
        .arg("-version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn find_antlr_jar() -> Option<PathBuf> {
    // Check for common jar names in project root
    let jar_names = [
        "antlr4-rust.jar",
        "antlr4-4.13.2-complete.jar",
        "antlr4-complete.jar",
    ];

    for jar_name in &jar_names {
        let jar_path = Path::new(jar_name);
        if jar_path.exists() {
            return Some(jar_path.to_path_buf());
        }
    }

    // Check for any antlr*.jar file
    if let Ok(entries) = fs::read_dir(".") {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("antlr") && name.ends_with(".jar") {
                    println!("cargo:warning=Found ANTLR jar: {}", path.display());
                    return Some(path);
                }
            }
        }
    }

    None
}
