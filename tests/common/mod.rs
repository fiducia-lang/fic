//! Shared helpers for the demo-driven integration tests (`pancake_emit.rs`,
//! `ivpump_emit.rs`): locating a demo, parsing it the way the CLI does,
//! reading its captured fixtures, and comparing against its XTA snapshot.

#![allow(dead_code)]

use std::env;
use std::fs;
use std::path::PathBuf;

use fic::ast::{Fiducia, PdProgram};
use fic::parser::{parse_program, parse_system};

/// One demo under `demo/<name>/` with its protection domains.
pub struct Demo {
    /// Directory name, `.fis` stem and snapshot directory name.
    pub name: &'static str,
    /// Protection domains with a `.fi` program, in `.fis` order.
    pub pds: &'static [&'static str],
}

pub fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The `fic` binary under test.
pub fn fic_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fic")
}

impl Demo {
    pub fn dir(&self) -> PathBuf {
        manifest_dir().join("demo").join(self.name)
    }

    /// `tests/uppaal/<name>/expected.xml`.
    pub fn expected_xml(&self) -> PathBuf {
        manifest_dir()
            .join("tests/uppaal")
            .join(self.name)
            .join("expected.xml")
    }

    /// A captured fixture, `tests/pancake/<name>.<suffix>`.
    pub fn fixture(&self, suffix: &str) -> String {
        let path = manifest_dir()
            .join("tests/pancake")
            .join(format!("{}.{suffix}", self.name));
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    pub fn fixture_path(&self, suffix: &str) -> PathBuf {
        manifest_dir()
            .join("tests/pancake")
            .join(format!("{}.{suffix}", self.name))
    }

    /// A scratch path unique to this demo and purpose.
    pub fn temp(&self, purpose: &str) -> PathBuf {
        env::temp_dir().join(format!("fic-{}-{purpose}", self.name))
    }

    /// Parse the demo the way the CLI does: one `.fis` plus one `.fi` per
    /// PD, the PD name coming from the file stem.
    pub fn project(&self) -> Fiducia {
        let dir = self.dir();
        let fis = dir.join(format!("{}.fis", self.name));
        let mut system =
            parse_system(&fs::read_to_string(&fis).expect("read .fis")).expect("parse .fis");
        system.filename = fis.display().to_string();

        let mut programs = Vec::new();
        for pd in self.pds {
            let path = dir.join(format!("{pd}.fi"));
            let mut program =
                parse_program(&fs::read_to_string(&path).expect("read .fi")).expect("parse .fi");
            program.filename = path.display().to_string();
            programs.push(PdProgram {
                pd_name: (*pd).to_string(),
                program,
            });
        }
        Fiducia { system, programs }
    }

    /// Compare against the committed snapshot, or refresh it under
    /// `UPDATE_EXPECTED=1`.
    pub fn check_snapshot(&self, generated: &str, context: &str) {
        let expected = self.expected_xml();
        if env::var_os("UPDATE_EXPECTED").is_some() {
            fs::create_dir_all(expected.parent().unwrap()).expect("create snapshot dir");
            fs::write(&expected, generated).expect("write snapshot");
            eprintln!("UPDATE_EXPECTED=1 set — wrote {}", expected.display());
            return;
        }
        let want = fs::read_to_string(&expected)
            .unwrap_or_else(|e| panic!("read expected {}: {e}", expected.display()));
        assert_eq!(
            generated, want,
            "{context}: XTA snapshot mismatch for {} — set UPDATE_EXPECTED=1 to refresh after \
             intentional changes",
            self.name
        );
    }
}

/// Path to the `cake` binary, or `None` when the toolchain is not configured.
pub fn cake() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("CAKE_ML")?);
    assert!(
        path.exists(),
        "CAKE_ML points at {} which does not exist",
        path.display()
    );
    Some(path)
}

/// `true` when a `cake` binary is on `PATH` (the missing-toolchain test
/// then cannot observe the failure it is looking for).
pub fn cake_on_path() -> bool {
    env::var_os("PATH")
        .is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join("cake").is_file()))
}

/// The `# initial pancake program` section of a live `cake --explore` run
/// on `source`, for comparison with a captured fixture.
pub fn live_explore(cake: &std::path::Path, source: &std::path::Path) -> String {
    let output = std::process::Command::new(cake)
        .args(["--pancake", "--explore"])
        .stdin(fs::File::open(source).expect("open fixture source"))
        .output()
        .expect("run cake");
    assert!(
        output.status.success(),
        "cake --explore failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .split("\n# after")
        .next()
        .expect("initial program section")
        .to_string()
}

/// Run every query of `query_file` against `model` with `verifyta`,
/// asserting each is satisfied.
pub fn assert_queries_hold(
    verifyta: &std::path::Path,
    model: &std::path::Path,
    query_file: &std::path::Path,
    count: u32,
) {
    for index in 0..count {
        let output = std::process::Command::new(verifyta)
            .arg("--query-index")
            .arg(index.to_string())
            .arg(model)
            .arg(query_file)
            .output()
            .expect("run verifyta");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            text.contains("Formula is satisfied") && !text.contains("NOT satisfied"),
            "query {index} of {} did not hold:\n{text}",
            query_file.display()
        );
    }
}
