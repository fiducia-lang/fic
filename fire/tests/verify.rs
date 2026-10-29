//! `fire verify` end to end, where its tools are installed: the code
//! verifiers run before the model checker, and a contract they cannot
//! prove fails the run before verifyta is reached.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Whether Frama-C with the `fic-acsl` plugin runs here, as `fire`'s C
/// verifier resolves it (`$FRAMAC`, `$FIC_ACSL_PLUGIN`).
fn frama_c_available() -> bool {
    let binary = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    let mut cmd = Command::new(binary);
    if let Ok(plugin) = env::var("FIC_ACSL_PLUGIN") {
        cmd.arg("-load-module").arg(plugin);
    }
    cmd.arg("-fic-acsl-json")
        .arg("-version")
        .output()
        .is_ok_and(|out| out.status.success())
}

/// The `fic` binary `fire` will find: `$FIRE_FIC`, else the one built
/// beside `fire` (`cargo test` of the workspace builds both).
fn fic() -> Option<PathBuf> {
    if let Ok(path) = env::var("FIRE_FIC") {
        return Some(PathBuf::from(path));
    }
    let beside = Path::new(env!("CARGO_BIN_EXE_fire")).parent()?.join("fic");
    beside.exists().then_some(beside)
}

/// The files directly in `from`, copied into `to`.
fn copy_files(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::copy(&path, to.join(path.file_name().unwrap())).unwrap();
        }
    }
}

/// A fixture project copied to a fresh temporary directory: `fire` writes
/// `include/gen/` and `build/` into the project, and the source tree may
/// be read-only. `fire.toml` names the C verifier, as `demo/pingpong`'s does.
fn fresh_project(fixture: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests")
        .join(fixture);
    let dir = env::temp_dir().join(format!("fire-{fixture}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    copy_files(&src, &dir);
    // The queries live in the project's `spec/`.
    if src.join("spec").is_dir() {
        fs::create_dir_all(dir.join("spec")).unwrap();
        copy_files(&src.join("spec"), &dir.join("spec"));
    }
    fs::write(
        dir.join("fire.toml"),
        "[project]\n\
         name = \"verify-false-ensures\"\n\
         src = \".\"\n\n\
         [run]\n\
         mode = \"qemu\"\n\
         args = []\n\n\
         [run.target]\n\
         board = \"qemu_virt_aarch64\"\n\
         profile = \"debug\"\n\
         allow_wf2_cycles = true\n\n\
         [verify.model_checker]\n\
         mode = \"verifyta\"\n\n\
         [[verify.code_verifier]]\n\
         language = \"c\"\n\
         args = [\"-wp-rte\", \"-wp-prover\", \"qed\"]\n",
    )
    .unwrap();
    dir
}

/// A C contract Frama-C cannot prove (an `ensures` that is false) makes
/// `fire verify` fail at the contracts, and the model checker never runs:
/// the model assumes the contracts, so its answer would not hold.
#[test]
fn a_false_ensures_fails_before_the_model_checker() {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with fic-acsl not found ($FRAMAC, $FIC_ACSL_PLUGIN)");
        return;
    }
    let Some(fic) = fic() else {
        eprintln!("skipping: no fic binary beside fire and $FIRE_FIC unset");
        return;
    };
    let project = fresh_project("verify-false-ensures");
    let report = project.join("report.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_fire"))
        .env("FIRE_FIC", &fic)
        .args(["verify", project.to_str().unwrap(), "-o"])
        .arg(&report)
        .output()
        .expect("fire runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "expected fire verify to fail:\n{stderr}"
    );
    let text = fs::read_to_string(&report).unwrap_or_default();
    assert!(
        text.lines()
            .any(|l| l.starts_with("verify contracts") && l.contains("result: FAIL")),
        "expected the contracts to FAIL in the report:\n{text}\n{stderr}"
    );
    assert!(
        !text.contains("verify deadlock") && !stderr.contains("Running verifyta"),
        "verifyta must not run after a failed contract:\n{text}\n{stderr}"
    );
    let _ = fs::remove_dir_all(&project);
}
