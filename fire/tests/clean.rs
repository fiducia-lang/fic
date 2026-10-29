//! `fire clean` end to end: it removes what is generated, creates nothing,
//! and refuses a directory that is not a project.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// `demo/pingpong`'s sources in a fresh temporary directory, with generated
/// files planted: `build/` (a stale GUI layout among them), `include/gen/`,
/// and a header of the user's own.
fn planted(name: &str) -> PathBuf {
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo/pingpong");
    let dir = std::env::temp_dir().join(format!("fire_test_clean_{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("include")).unwrap();
    for file in [
        "fire.toml",
        "pingpong.fis",
        "ping.fi",
        "pong.fi",
        "pingpong.c",
    ] {
        fs::copy(demo.join(file), dir.join(file)).unwrap();
    }
    fs::create_dir_all(dir.join("build/gen")).unwrap();
    fs::write(dir.join("build/pingpong.ugi"), "stale").unwrap();
    fs::write(dir.join("build/gen/x.c"), "").unwrap();
    fs::create_dir_all(dir.join("include/gen")).unwrap();
    fs::write(dir.join("include/gen/types.h"), "").unwrap();
    fs::write(dir.join("include/mine.h"), "").unwrap();
    dir
}

fn fire(cwd: &Path, args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fire"))
        .arg("clean")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to run fire")
}

fn assert_cleaned(dir: &Path) {
    assert!(!dir.join("build").exists());
    assert!(!dir.join("include/gen").exists());
    assert!(dir.join("include/mine.h").exists());
    assert!(dir.join("pingpong.fis").exists());
}

#[test]
fn removes_build_and_generated_headers_only() {
    let dir = planted("named");
    let out = fire(&dir, &[&dir]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_cleaned(&dir);
    let again = fire(&dir, &[&dir]);
    assert!(again.status.success());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn runs_in_the_project_directory() {
    let dir = planted("cwd");
    assert!(fire(&dir, &[]).status.success());
    assert_cleaned(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn removes_an_include_it_leaves_empty_and_creates_no_build() {
    let dir = planted("empty");
    fs::remove_file(dir.join("include/mine.h")).unwrap();
    fs::remove_dir_all(dir.join("build")).unwrap();
    assert!(fire(&dir, &[]).status.success());
    assert!(!dir.join("include").exists());
    assert!(!dir.join("build").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn refuses_a_directory_without_fire_toml() {
    let dir = planted("nottoml");
    fs::remove_file(dir.join("fire.toml")).unwrap();
    let named = fire(&dir, &[&dir]);
    assert!(!named.status.success());
    assert!(String::from_utf8_lossy(&named.stderr).contains("no fire.toml in"));
    let cwd = fire(&dir, &[]);
    assert!(String::from_utf8_lossy(&cwd.stderr).contains("or pass its path"));
    assert!(dir.join("build/pingpong.ugi").exists());
    let _ = fs::remove_dir_all(&dir);
}
