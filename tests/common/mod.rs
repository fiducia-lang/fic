//! Helpers the integration tests share; each `tests/*.rs` is a crate of
//! its own.
#![allow(dead_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicUsize, Ordering};

use fic::ast::{ChannelKind, ProtectionDomainDecl, RawAst, System};
use fic::frontend::check_imports;
use fic::parser::{parse_program, parse_system};
use fic::xta_backend::xta::ProcLocalDecl;

/// The crate root.
pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The `fic` binary Cargo built for these tests.
pub fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

/// A Fiducia project from inline sources, bound as the front end binds
/// it: one program per protection domain, `<name>.fi`, imports classified;
/// a PD given no source has the least program that is a Microkit PD. With
/// no source at all the project is the `.fis` alone.
pub fn project(fis: &str, programs: &[(&str, &str)]) -> RawAst {
    let mut system = parse_system(fis).expect("fis parses");
    system.filename = String::from("test.fis");
    let given = programs;
    for pd in &mut system.protection_domains {
        pd.fi = format!("{}.fi", pd.name).into();
    }
    let programs = system
        .protection_domains
        .iter()
        .filter(|_| !given.is_empty())
        .map(|pd| {
            let src = given
                .iter()
                .find(|(name, _)| *name == pd.name)
                .map_or_else(|| least_program(&system, pd), |(_, src)| (*src).to_owned());
            let program = parse_program(&src).expect("fi parses");
            check_imports(&program, &src).expect("imports fic can read");
            program
        })
        .collect();
    RawAst { system, programs }
}

/// [`project`] with one program, `pd`'s.
pub fn single(fis: &str, pd: &str, fi: &str) -> RawAst {
    project(fis, &[(pd, fi)])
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
    verify_in_verifyta(verifyta, model, "E<> true\n")
}

/// verifyta's report on `model` against `queries` (a `.q` file's text),
/// stdout and stderr together.
pub fn verify_in_verifyta(verifyta: &Path, model: &str, queries: &str) -> String {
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
    fs::write(dir.join("m.q"), queries).unwrap();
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

/// Test support: the least program that is a Microkit PD, for a PD a test
/// gives no source: both entry points bound, the handler receive-headed
/// on `pd`'s IRQ or a channel it receives on, `Skip` when it has neither
/// (the front end then rejects it).
fn least_program(system: &System, pd: &ProtectionDomainDecl) -> String {
    let head =
        if let Some(irq) = pd.irq {
            format!("irq?{irq} -> Notified()")
        } else if let Some(ch) = system.channels.iter().find(|c| {
            c.receiver == pd.name || (c.kind == ChannelKind::AsyncBi && c.sender == pd.name)
        }) {
            let binder = if ch.buffer.is_some() { "x" } else { "" };
            format!("{}?{binder} -> Notified()", ch.name)
        } else {
            "Skip".to_owned()
        };
    format!(
        "@bind(microkit.init)\nproc Init() {{ Skip; }}\n\
         @bind(microkit.notified)\nproc Notified() {{ {head}; }}\n"
    )
}
