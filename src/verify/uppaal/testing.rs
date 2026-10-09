//! Test support: loading a printed model in verifyta, where it is installed.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::ast::{Fiducia, PdProgram};
use crate::parser::{parse_program, parse_system};
use crate::verify::uppaal::xta::ProcLocalDecl;

/// `$VERIFYTA`, else `verifyta` on `PATH`; `None` where neither exists, and
/// a test that needs it skips.
pub(super) fn verifyta() -> Option<PathBuf> {
    env::var_os("VERIFYTA")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| which::which("verifyta").ok())
}

/// verifyta's report on `model` against one trivial query, stdout and
/// stderr together.
pub(super) fn load_in_verifyta(verifyta: &Path, model: &str) -> String {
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
pub(super) fn accepted(report: &str) -> bool {
    report.contains("Formula is satisfied") && !report.contains("error")
}

/// A system with one program, that of `pd`.
pub(super) fn project(fis: &str, pd: &str, fi: &str) -> Fiducia {
    let mut system = parse_system(fis).expect("fis parses");
    system.filename = "test.fis".to_owned();
    let mut program = parse_program(fi).expect("fi parses");
    program.filename = format!("{pd}.fi");
    program.resolve_imports_as_written();
    Fiducia {
        system,
        programs: vec![PdProgram {
            pd_name: pd.to_owned(),
            program,
        }],
    }
}

/// A template's declarations as one block of text, for assertions to match
/// against.
pub(super) fn decl_text(decls: &[ProcLocalDecl]) -> String {
    decls
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}
