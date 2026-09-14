//! Integration tests for Pancake imports, exercised against `demo/pingpongpan`.
//!
//! Three layers, so the interesting part runs everywhere:
//!
//! 1. **Cake-free (always run):** the front-end accepts the demo, the C
//!    backend emits prototypes and runtime glue, and — the important one —
//!    the UPPAAL model built from a *captured* `cake --explore` listing
//!    (`tests/pancake/pingpongpan.explore.sexp`) matches the committed
//!    snapshot. So CI checks contract-to-model translation without the
//!    CakeML toolchain. To refresh after an intentional change:
//!
//!    ```text
//!    UPDATE_EXPECTED=1 cargo test --test pancake_emit
//!    ```
//!
//! 2. **`CAKE_ML`-gated:** the live compiler's listing still matches the
//!    fixture (drift check), and the real `--emit=xta` pipeline reproduces
//!    the same snapshot.
//!
//! 3. **`FIC_VERIFYTA` / `GCC`+`LD`-gated:** the queries hold of the model,
//!    and the image builds with the Pancake object linked in.
//!
//! Contract *proving* (`pancake2viper`) is `fire verify`'s job, not fic's,
//! so it is not exercised here.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fic::ast::{Fiducia, PdProgram};
use fic::pancake::contracts_from_explore;
use fic::parser::{parse_program, parse_system};
use fic::uppaal::emit_with_contracts;

/// The demo these tests run against.
const DEMO: &str = "pingpongpan";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn demo_dir() -> PathBuf {
    manifest_dir().join("demo").join(DEMO)
}

fn fixture(name: &str) -> String {
    let path = manifest_dir().join("tests/pancake").join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn expected_xml_path() -> PathBuf {
    manifest_dir()
        .join("tests/uppaal")
        .join(DEMO)
        .join("expected.xml")
}

fn temp(name: &str) -> PathBuf {
    env::temp_dir().join(format!("fic-{DEMO}-{name}"))
}

/// Parse the demo the way the CLI does: one `.fis` plus one `.fi` per PD,
/// the PD name coming from the file stem.
fn project() -> Fiducia {
    let dir = demo_dir();
    let fis = dir.join(format!("{DEMO}.fis"));
    let mut system =
        parse_system(&fs::read_to_string(&fis).expect("read .fis")).expect("parse .fis");
    system.filename = fis.display().to_string();

    let mut programs = Vec::new();
    for pd in ["ping", "pong"] {
        let path = dir.join(format!("{pd}.fi"));
        let mut program =
            parse_program(&fs::read_to_string(&path).expect("read .fi")).expect("parse .fi");
        program.filename = path.display().to_string();
        programs.push(PdProgram {
            pd_name: pd.to_string(),
            program,
        });
    }
    Fiducia { system, programs }
}

/// Compare against the committed snapshot, or refresh it under
/// `UPDATE_EXPECTED=1`.
fn check_snapshot(generated: &str, context: &str) {
    let expected = expected_xml_path();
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
        "{context}: XTA snapshot mismatch — set UPDATE_EXPECTED=1 to refresh after \
         intentional changes"
    );
}

// ----- cake-free ---------------------------------------------------------

/// The front end accepts a project with Pancake imports without any
/// Pancake toolchain: `--check` never reads contracts.
#[test]
fn test_pingpongpan_front_end_needs_no_cake() {
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([
            demo_dir().to_str().unwrap(),
            "--check",
            // ping <-> pong is a 2-cycle; the .q file is the deadlock authority.
            "--allow-wf2-cycles",
        ])
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "fic --check failed: {stderr}");
    assert!(stderr.contains("Type-checked"), "{stderr}");
}

/// The C backend declares every called Pancake function, carries the CakeML
/// runtime glue, starts the runtime before the boot body, and writes the
/// Pancake data-layer header — all without running cake.
#[test]
fn test_pingpongpan_emit_c() {
    let out_dir = temp("gen-c");
    let _ = fs::remove_dir_all(&out_dir);
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=c", "-o"])
        .arg(&out_dir)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "fic --emit=c failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let ping = fs::read_to_string(out_dir.join("ping.c")).expect("read ping.c");
    assert!(
        ping.contains("/* Pancake leaf `io`: pingpong.pnk"),
        "{ping}"
    );
    assert!(ping.contains("extern uint64_t say_ping(void);"), "{ping}");
    assert!(ping.contains("extern uint64_t tally(uint64_t);"), "{ping}");
    assert!(
        ping.contains("extern uint64_t keep_playing(uint64_t);"),
        "{ping}"
    );
    assert!(ping.contains("extern void cml_main(void);"), "{ping}");
    assert!(
        ping.contains("static void fic_pancake_init(void)"),
        "{ping}"
    );
    assert!(ping.contains("rounds = tally(rounds);"), "{ping}");
    assert!(ping.contains("keep_playing(rounds)"), "{ping}");
    // The runtime must be up before anything can call an export.
    let init_at = ping.find("void init(void) {").expect("init()");
    let start = ping[init_at..]
        .find("fic_pancake_init();")
        .expect("runtime start");
    let notify = ping[init_at..].find("microkit_notify").expect("first send");
    assert!(start < notify, "runtime started too late:\n{ping}");

    // pong calls only say_pong.
    let pong = fs::read_to_string(out_dir.join("pong.c")).expect("read pong.c");
    assert!(pong.contains("extern uint64_t say_pong(void);"), "{pong}");
    assert!(!pong.contains("extern uint64_t tally"), "{pong}");

    // The data layer reaches Pancake as plain #defines.
    let types = fs::read_to_string(out_dir.join("pingpongpan_types.pnk")).expect("read types.pnk");
    assert!(types.contains("#define ROUNDS 5"), "{types}");
    assert!(!types.contains("#include"), "{types}");

    let _ = fs::remove_dir_all(&out_dir);
}

/// The heart of the demo: contract summaries become the model. Built from a
/// captured explorer listing, so it runs without the CakeML toolchain.
#[test]
fn test_pingpongpan_xta_snapshot_from_fixture() {
    let fiducia = project();
    let listing = fixture("pingpongpan.explore.sexp");
    let preprocessed = fixture("pingpongpan.pp.pnk");
    let contracts =
        contracts_from_explore(&fiducia, |_| Ok((listing.clone(), preprocessed.clone())))
            .expect("contracts load");

    let out = temp("fixture.xml");
    emit_with_contracts(&fiducia, &contracts, out.to_str().unwrap()).expect("emit");
    let generated = fs::read_to_string(&out).expect("read generated model");

    // The two contracts are what the model says about the two calls.
    assert!(
        generated.contains("rounds = (rounds) + (1);"),
        "tally's `ensures retval == r + 1` should be the update:\n{generated}"
    );
    assert!(
        generated.contains("(rounds) &lt; (5)"),
        "keep_playing's `ensures` should be the guard:\n{generated}"
    );
    check_snapshot(&generated, "fixture");
    let _ = fs::remove_file(&out);
}

/// Without contracts the same calls fall back to the opaque encoding every
/// C import gets — the behaviour this demo exists to improve on (#262).
#[test]
fn test_without_contracts_calls_are_opaque() {
    let fiducia = project();
    let out = temp("opaque.xml");
    emit_with_contracts(&fiducia, &Default::default(), out.to_str().unwrap()).expect("emit");
    let generated = fs::read_to_string(&out).expect("read generated model");
    assert!(
        generated.contains("rounds = /* io.tally() */ 0;"),
        "{generated}"
    );
    assert!(
        generated.contains("/* io.keep_playing() */ 0"),
        "{generated}"
    );
    let _ = fs::remove_file(&out);
}

// ----- CakeML-gated ------------------------------------------------------

/// Path to the `cake` binary, or `None` when the toolchain is not configured.
fn cake() -> Option<PathBuf> {
    let path = PathBuf::from(env::var_os("CAKE_ML")?);
    assert!(
        path.exists(),
        "CAKE_ML points at {} which does not exist",
        path.display()
    );
    Some(path)
}

/// The captured listing still matches what the compiler produces, so the
/// cake-free tests above are checking today's format.
#[test]
fn test_explorer_fixture_is_current() {
    let Some(cake) = cake() else {
        eprintln!("CAKE_ML unset — skipping explorer fixture drift check");
        return;
    };
    let source = manifest_dir().join("tests/pancake/pingpongpan.pp.pnk");
    let output = Command::new(&cake)
        .args(["--pancake", "--explore"])
        .stdin(fs::File::open(&source).expect("open fixture source"))
        .output()
        .expect("run cake");
    assert!(
        output.status.success(),
        "cake --explore failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let initial: String = stdout
        .split("\n# after")
        .next()
        .expect("initial program section")
        .to_string();
    let want = fixture("pingpongpan.explore.sexp");
    assert_eq!(
        initial.trim_end(),
        want.trim_end(),
        "tests/pancake/pingpongpan.explore.sexp is stale — regenerate it from \
         `cake --pancake --explore < tests/pancake/pingpongpan.pp.pnk`"
    );
}

/// The real pipeline — preprocess, `cake --explore`, substitute — reproduces
/// the snapshot the fixture test checks.
#[test]
fn test_pingpongpan_xta_cli_matches_snapshot() {
    if cake().is_none() {
        eprintln!("CAKE_ML unset — skipping live --emit=xta test");
        return;
    }
    let out = temp("cli.xml");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "fic --emit=xta failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = fs::read_to_string(&out).expect("read generated model");
    check_snapshot(&generated, "cli");

    // fic leaves the exact program it read contracts from for pancake2viper.
    let pp = demo_dir().join("build/gen/ping_pancake.pnk");
    assert!(pp.is_file(), "expected {} for `fire verify`", pp.display());
    let _ = fs::remove_file(&out);
}

// ----- verifyta-gated ----------------------------------------------------

/// The demo's own queries hold of the model the contracts produced.
#[test]
fn test_pingpongpan_queries_hold() {
    let Some(verifyta) = env::var_os("FIC_VERIFYTA").map(PathBuf::from) else {
        eprintln!("FIC_VERIFYTA unset — skipping verifyta tests");
        return;
    };
    let model = expected_xml_path();
    let query = demo_dir().join(format!("{DEMO}.q"));
    for index in 0..4 {
        let output = Command::new(&verifyta)
            .arg("--query-index")
            .arg(index.to_string())
            .arg(&model)
            .arg(&query)
            .output()
            .expect("run verifyta");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            text.contains("Formula is satisfied") && !text.contains("NOT satisfied"),
            "query {index} did not hold:\n{text}"
        );
    }
}

// ----- image-gated -------------------------------------------------------

/// The whole build: cake compiles the Pancake program, the cross toolchain
/// assembles and links it beside the generated C, and the image packs.
#[test]
fn test_pingpongpan_image() {
    if env::var("GCC").is_err() || env::var("LD").is_err() {
        eprintln!("test_pingpongpan_image: SKIPPED — GCC/LD cross-compiler env vars not set");
        return;
    }
    if cake().is_none() {
        eprintln!("test_pingpongpan_image: SKIPPED — CAKE_ML not set");
        return;
    }
    let img = temp("image.img");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([
            demo_dir().to_str().unwrap(),
            "--board",
            "qemu_virt_aarch64",
            "--build-profile",
            "debug",
            "--allow-wf2-cycles",
            "--output",
        ])
        .arg(&img)
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "image generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(img.exists(), "image not written: {}", img.display());

    // The Pancake object really is part of the build.
    let obj = demo_dir().join("build/ping_pnk.o");
    assert!(obj.is_file(), "expected {}", obj.display());
    let _ = fs::remove_file(&img);
}

/// A `.pnk` import without `CAKE_ML` (or `cake` on PATH) fails loudly at
/// `--emit=xta`, naming the variable — never silently emitting stubs.
#[test]
fn test_missing_cake_is_reported() {
    if which_cake_on_path() {
        eprintln!("`cake` is on PATH — skipping missing-toolchain test");
        return;
    }
    let out = temp("nocake.xml");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([demo_dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(!output.status.success(), "expected failure without cake");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("CAKE_ML"), "{stderr}");
}

fn which_cake_on_path() -> bool {
    env::var_os("PATH")
        .is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join("cake").is_file()))
}

/// Every file the tests reference exists (a rename should fail here, not in
/// an assertion further down).
#[test]
fn test_fixtures_present() {
    for path in [
        demo_dir().join(format!("{DEMO}.fis")),
        demo_dir().join("pingpong.pnk"),
        demo_dir().join("pingpong_ffi.c"),
        demo_dir().join(format!("{DEMO}.q")),
        manifest_dir().join("tests/pancake/pingpongpan.pp.pnk"),
        manifest_dir().join("tests/pancake/pingpongpan.explore.sexp"),
    ] {
        assert!(Path::new(&path).is_file(), "missing {}", path.display());
    }
}
