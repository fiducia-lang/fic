//! `fire verify` end to end, where its tools are installed: the code
//! verifiers run before the model checker, and a contract they cannot
//! prove fails the run before verifyta is reached.

use std::env;
use std::fmt::Write as _;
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
/// be read-only. `fire.toml` names the C verifier, as `demo/pingpong`'s
/// does, with `assume` as its assumed functions; `test` keeps the tests'
/// directories apart. The model is built, as `fire verify` only verifies:
/// that also writes `include/gen/types.h`, which the C includes.
///
/// The fixture's C includes each of `headers`. A header given with a text
/// stands for a library's: it is written outside the project, because a
/// header with contracts inside the project needs its `.c`. A header given
/// without a text is one fic generates (`gen/mem.h`).
fn fresh_project(
    fixture: &str,
    test: &str,
    assume: &[&str],
    headers: &[(&str, Option<&str>)],
    fic: &Path,
) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests")
        .join(fixture);
    let dir = env::temp_dir().join(format!("fire-{fixture}-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    copy_files(&src, &dir);
    // The queries live in the project's `spec/`.
    if src.join("spec").is_dir() {
        fs::create_dir_all(dir.join("spec")).unwrap();
        copy_files(&src.join("spec"), &dir.join("spec"));
    }
    let assume = assume
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        dir.join("fire.toml"),
        format!(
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
         args = [\"-wp-rte\", \"-wp-prover\", \"qed\"]\n\
         assume = [{assume}]\n"
        ),
    )
    .unwrap();
    let mut includes = String::new();
    for (name, text) in headers {
        let include = if let Some(text) = text {
            let outside = dir.with_extension("lib");
            fs::create_dir_all(&outside).unwrap();
            fs::write(outside.join(name), text).unwrap();
            outside.join(name).display().to_string()
        } else {
            (*name).to_string()
        };
        let _ = writeln!(includes, "#include \"{include}\"");
    }
    if !includes.is_empty() {
        let c = dir.join("pingpong.c");
        let body = fs::read_to_string(&c).unwrap();
        fs::write(&c, includes + &body).unwrap();
    }
    let built = Command::new(env!("CARGO_BIN_EXE_fire"))
        .env("FIRE_FIC", fic)
        .args(["build", "--target=xta", dir.to_str().unwrap()])
        .output()
        .expect("fire runs");
    assert!(
        built.status.success(),
        "expected fire build to write the model:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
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
    let project = fresh_project("verify-false-ensures", "unproved", &[], &[], &fic);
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
        !text.contains("goals: 0/0"),
        "expected WP to have run and left a goal unproved, not to have stopped before:\n{text}\n{stderr}"
    );
    assert!(
        !text.contains("verify deadlock") && !stderr.contains("Running verifyta"),
        "verifyta must not run after a failed contract:\n{text}\n{stderr}"
    );
    let _ = fs::remove_dir_all(&project);
}

/// `fire verify` on the fixture with `assume` set and `headers` included,
/// and its report file.
fn verify_assuming(
    test: &str,
    assume: &[&str],
    headers: &[(&str, Option<&str>)],
) -> Option<(String, String)> {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with fic-acsl not found ($FRAMAC, $FIC_ACSL_PLUGIN)");
        return None;
    }
    let Some(fic) = fic() else {
        eprintln!("skipping: no fic binary beside fire and $FIRE_FIC unset");
        return None;
    };
    let project = fresh_project("verify-false-ensures", test, assume, headers, &fic);
    let report = project.join("report.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_fire"))
        .env("FIRE_FIC", &fic)
        .args(["verify", project.to_str().unwrap(), "-o"])
        .arg(&report)
        .output()
        .expect("fire runs");
    let text = fs::read_to_string(&report).unwrap_or_default();
    let _ = fs::remove_dir_all(&project);
    Some((text, String::from_utf8_lossy(&out.stderr).into_owned()))
}

/// An assumed function is not proved, false `ensures` or not: the
/// contracts pass on the functions that are left, and the report names the
/// one taken on trust.
#[test]
fn an_assumed_function_is_reported_and_not_proved() {
    let Some((text, stderr)) = verify_assuming("assumed", &["keep_playing"], &[]) else {
        return;
    };
    assert!(
        text.lines().any(|l| l.starts_with("verify contracts")
            && l.contains("result: PASS")
            && l.ends_with("assumed: 1")),
        "expected the contracts to PASS with one assumed:\n{text}\n{stderr}"
    );
    let row = text
        .lines()
        .position(|l| l.contains("pingpong.c, 1 function not proved") && l.ends_with("ASSUMED"))
        .unwrap_or_else(|| panic!("expected an ASSUMED row:\n{text}\n{stderr}"));
    assert!(
        text.lines()
            .nth(row + 1)
            .is_some_and(|l| l.trim() == "keep_playing"),
        "expected the assumed function under its row:\n{text}"
    );
}

/// A header found only through `project.include` reaches Frama-C, as it
/// reaches `fic`: the contracts are proved, where the preprocessor would
/// otherwise stop at the `#include`.
#[test]
fn a_header_on_project_include_reaches_frama_c() {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with fic-acsl not found ($FRAMAC, $FIC_ACSL_PLUGIN)");
        return;
    }
    let Some(fic) = fic() else {
        eprintln!("skipping: no fic binary beside fire and $FIRE_FIC unset");
        return;
    };
    let project = fresh_project(
        "verify-false-ensures",
        "include",
        &["keep_playing"],
        &[],
        &fic,
    );
    let vendor = project.with_extension("vendor");
    fs::create_dir_all(&vendor).unwrap();
    fs::write(vendor.join("bonus.h"), "#define BONUS 0\n").unwrap();
    let c = project.join("pingpong.c");
    let body = fs::read_to_string(&c).unwrap();
    fs::write(&c, format!("#include \"bonus.h\"\n{body}")).unwrap();
    let toml = project.join("fire.toml");
    let manifest = fs::read_to_string(&toml).unwrap().replace(
        "src = \".\"\n",
        &format!("src = \".\"\ninclude = [\"{}\"]\n", vendor.display()),
    );
    fs::write(&toml, manifest).unwrap();

    let fire = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fire"))
            .env("FIRE_FIC", &fic)
            .args(args)
            .output()
            .expect("fire runs")
    };
    let dir = project.to_str().unwrap();
    let built = fire(&["build", "--target=xta", dir]);
    let report = project.join("report.txt");
    let verified = fire(&["verify", dir, "-o", report.to_str().unwrap()]);
    let text = fs::read_to_string(&report).unwrap_or_default();
    let _ = fs::remove_dir_all(&project);
    let _ = fs::remove_dir_all(&vendor);

    assert!(
        built.status.success(),
        "expected fire build to find bonus.h:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert!(
        text.lines()
            .any(|l| l.starts_with("verify contracts") && l.contains("result: PASS")),
        "expected the contracts to PASS with bonus.h on the include path:\n{text}\n{}",
        String::from_utf8_lossy(&verified.stderr)
    );
}

/// A name no file defines is refused before Frama-C runs: a misspelt
/// `assume` must not read as an assumption.
#[test]
fn an_assumed_name_no_file_defines_is_an_error() {
    let Some((text, stderr)) = verify_assuming("misnamed", &["keep_playin"], &[]) else {
        return;
    };
    assert!(
        stderr.contains("`assume` names `keep_playin`"),
        "expected the misspelt name to be refused:\n{stderr}"
    );
    assert!(
        !text.contains("ACSL:") && !stderr.contains("Running frama-c"),
        "frama-c must not run on a misspelt assumption:\n{text}\n{stderr}"
    );
}

/// Whether `fire` reported a `fic-acsl` plugin too old to print `defined`,
/// which happens when `$FIC_ACSL_PLUGIN` names another checkout's plugin.
/// `fire` cannot compute the external rows with it.
fn plugin_is_older(stderr: &str) -> bool {
    let older = stderr.contains("the fic-acsl plugin is older than this fire");
    if older {
        eprintln!("skipping: the fic-acsl plugin found is older than this fire");
    }
    older
}

/// Frama-C uses, without proving it, a contract on a function that no
/// project file defines. The report has one row per header for these:
/// `EXTERNAL` for fic's memory routines, which fic proves, and `ASSUMED`
/// for a vendor's, which also count in the `assumed` total.
#[test]
fn a_contract_with_no_body_in_the_project_is_reported() {
    let vendor = "/*@ assigns \\nothing; */\nint vendor_read(int reg);\n";
    let headers = [("vendor.h", Some(vendor)), ("gen/mem.h", None)];
    let Some((text, stderr)) = verify_assuming("external", &["keep_playing"], &headers) else {
        return;
    };
    if plugin_is_older(&stderr) {
        return;
    }
    let row = |label: &str, badge: &str| {
        text.lines()
            .position(|l| l.contains(label) && l.ends_with(badge))
            .unwrap_or_else(|| panic!("expected a `{label}` {badge} row:\n{text}\n{stderr}"))
    };
    let vendor = row("vendor.h, 1 function not proved", "ASSUMED");
    assert_eq!(
        text.lines().nth(vendor + 1).map(str::trim),
        Some("vendor_read")
    );
    let mem = row(
        "ACSL: include/gen/mem.h, 6 functions proved by fic",
        "EXTERNAL",
    );
    assert!(
        text.lines()
            .nth(mem + 1)
            .is_some_and(|l| l.contains("memcpy") && l.contains("fi_memcpy_u8")),
        "expected the routines under their row:\n{text}"
    );
    assert!(
        text.lines().any(|l| l.starts_with("verify contracts")
            && l.contains("result: PASS")
            && l.contains("functions: 1")
            && l.contains("assumed: 2")
            && l.ends_with("external: 6")),
        "expected one function proved, keep_playing and vendor_read assumed, six external:\n{text}\n{stderr}"
    );
}

/// fic's proof of `gen/mem.h` covers only the text fic generates. With an
/// edited header the run fails at the contracts, on a row naming the
/// header, and the model checker never runs.
#[test]
fn an_edited_mem_h_fails_the_run() {
    if !frama_c_available() {
        eprintln!("skipping: frama-c with fic-acsl not found ($FRAMAC, $FIC_ACSL_PLUGIN)");
        return;
    }
    let Some(fic) = fic() else {
        eprintln!("skipping: no fic binary beside fire and $FIRE_FIC unset");
        return;
    };
    let headers = [("gen/mem.h", None)];
    let project = fresh_project(
        "verify-false-ensures",
        "edited",
        &["keep_playing"],
        &headers,
        &fic,
    );
    // A weakened `requires`; fic's marker is still there.
    let header = project.join("include/gen/mem.h");
    let written = fs::read_to_string(&header).unwrap();
    fs::write(
        &header,
        written.replacen("requires", "requires \\true ||", 1),
    )
    .unwrap();

    let report = project.join("report.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_fire"))
        .env("FIRE_FIC", &fic)
        .args(["verify", project.to_str().unwrap(), "-o"])
        .arg(&report)
        .output()
        .expect("fire runs");
    let text = fs::read_to_string(&report).unwrap_or_default();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = fs::remove_dir_all(&project);
    if plugin_is_older(&stderr) {
        return;
    }
    assert!(!out.status.success(), "expected the run to fail:\n{stderr}");
    assert!(
        text.lines().any(
            |l| l.contains("ACSL: include/gen/mem.h, generated code changed")
                && l.ends_with("FAIL")
        ),
        "expected a FAIL row for the edited header:\n{text}\n{stderr}"
    );
    assert!(
        text.lines()
            .any(|l| l.starts_with("verify contracts") && l.contains("result: FAIL")),
        "expected the contracts to FAIL in the report:\n{text}"
    );
    assert!(
        !stderr.contains("Running verifyta"),
        "verifyta must not run on contracts nobody proved:\n{stderr}"
    );
}

/// `demo/datadiode`'s contracts are proved, whatever the model checker then
/// does. `eth.c` and `util.c` pass. The report counts the nine functions
/// whose contracts are proved, nine assumed functions (the `virtio_net.c`
/// driver) and the six external ones of fic's memory routines. Needs the SMT prover the demo names, which why3 finds through
/// `$WHY3CONFIG` (the Nix shell and the `tests` check set it).
#[test]
fn datadiodes_contracts_are_proved() {
    if !frama_c_available() || env::var("WHY3CONFIG").is_err() {
        eprintln!("skipping: frama-c with fic-acsl, or $WHY3CONFIG, not found");
        return;
    }
    let Some(fic) = fic() else {
        eprintln!("skipping: no fic binary beside fire and $FIRE_FIC unset");
        return;
    };
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../demo/datadiode");
    let report = env::temp_dir().join(format!("fire-datadiode-{}.txt", std::process::id()));
    let fire = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fire"))
            .env("FIRE_FIC", &fic)
            .args(args)
            .output()
            .expect("fire runs")
    };
    let built = fire(&["build", "--target=xta", demo.to_str().unwrap()]);
    assert!(
        built.status.success(),
        "expected fire build to write the model:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = fire(&[
        "verify",
        demo.to_str().unwrap(),
        "-o",
        report.to_str().unwrap(),
    ]);
    let text = fs::read_to_string(&report).unwrap_or_default();
    let _ = fs::remove_file(&report);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if plugin_is_older(&stderr) {
        return;
    }
    assert!(
        text.lines().any(|l| l.starts_with("verify contracts")
            && l.contains("result: PASS")
            && l.contains("files: 3")
            && l.contains("functions: 9")
            && l.contains("assumed: 9")
            && l.ends_with("external: 6")),
        "expected eth.c and util.c proved, nine functions, nine assumed, six external:\n{text}\n{stderr}"
    );
}
