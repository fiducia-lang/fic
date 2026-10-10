//! Helpers shared by the integration tests; each `tests/*.rs` is its own
//! crate and uses some of them.
#![allow(dead_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};

use fic::ast::{Fiducia, PdProgram};
use fic::parser::{parse_program, parse_system};
use fic::verify::uppaal::xta::ProcLocalDecl;

/// The crate root.
pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The `fic` binary Cargo built for these tests.
pub fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

/// A Fiducia project from inline sources.
pub fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
    let system = parse_system(fis).expect("fis parses");
    let programs = programs
        .iter()
        .map(|(pd, src)| PdProgram {
            pd_name: (*pd).to_string(),
            program: parse_program(src).expect("fi parses"),
        })
        .collect();
    Fiducia { system, programs }
}

/// A system with one program, that of `pd`, named as on disk and its
/// imports resolved as written.
pub fn single(fis: &str, pd: &str, fi: &str) -> Fiducia {
    let mut fiducia = project(fis, &[(pd, fi)]);
    fiducia.system.filename = String::from("test.fis");
    for program in &mut fiducia.programs {
        program.program.filename = format!("{pd}.fi");
        for import in &mut program.program.imports {
            import.set_resolved(import.path().to_path_buf());
        }
    }
    fiducia
}

/// A template's declarations as one block of text.
pub fn decl_text(decls: &[ProcLocalDecl]) -> String {
    decls
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `$VERIFYTA`, else `verifyta` on `PATH`; `None` where neither exists, and
/// a test that needs it skips.
pub fn verifyta() -> Option<PathBuf> {
    env::var_os("VERIFYTA")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| which::which("verifyta").ok())
}

/// verifyta's report on `model` against one trivial query, stdout and
/// stderr together.
pub fn load_in_verifyta(verifyta: &Path, model: &str) -> String {
    // One directory per call: tests run in parallel within one process.
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("fic-xta-forms-{}-{call}", process::id()));
    fs::create_dir_all(&dir).unwrap();
    // verifyta picks its reader by the extension: XML, or the textual form.
    let name = if model.starts_with("<?xml") {
        "m.xml"
    } else {
        "m.xta"
    };
    fs::write(dir.join(name), model).unwrap();
    fs::write(dir.join("m.q"), "E<> true\n").unwrap();
    let out = Command::new(verifyta)
        .arg(dir.join(name))
        .arg(dir.join("m.q"))
        // verifyta 5.0.0 crashes when USER is unset.
        .env(
            "USER",
            env::var("USER").unwrap_or_else(|_| "fic".to_string()),
        )
        .output()
        .expect("run verifyta");
    fs::remove_dir_all(&dir).ok();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Whether verifyta accepted the model: the trivial query held and nothing
/// was reported as an error.
pub fn accepted(report: &str) -> bool {
    report.contains("Formula is satisfied") && !report.contains("error")
}
