//! Integration tests for Pancake imports, exercised against `demo/pingpongpan`.
//!
//! Three layers, so the interesting part runs everywhere:
//!
//! 1. **Cake-free (always run):** the front-end accepts the demo, the C
//!    backend emits prototypes and runtime glue, and — the important one —
//!    the UPPAAL model built from a *captured* `cake --explore` listing
//!    (`tests/pancake/pingpongpan.explore.sexp`) matches the committed
//!    snapshot. So CI checks contract-to-model translation without the
//!    `CakeML` toolchain. To refresh after an intentional change:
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
//! so it is not exercised here. Shared helpers live in `tests/common/`.

mod common;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use common::{assert_queries_hold, cake, cake_on_path, fic_bin, live_explore, Demo};
use fic::pancake::{contracts_from_explore, ContractTable};
use fic::uppaal::emit_with_contracts;

const DEMO: Demo = Demo {
    name: "pingpongpan",
    pds: &["ping", "pong"],
};

// ----- cake-free ---------------------------------------------------------

/// The front end accepts a project with Pancake imports without any
/// Pancake toolchain: `--check` never reads contracts.
#[test]
fn test_pingpongpan_front_end_needs_no_cake() {
    let output = Command::new(fic_bin())
        .args([
            DEMO.dir().to_str().unwrap(),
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

/// The C backend declares every called Pancake function, carries the `CakeML`
/// runtime glue, starts the runtime before the boot body, and writes the
/// Pancake data-layer header — all without running cake.
#[test]
fn test_pingpongpan_emit_c() {
    let out_dir = DEMO.temp("gen-c");
    let _ = fs::remove_dir_all(&out_dir);
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=c", "-o"])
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
/// captured explorer listing, so it runs without the `CakeML` toolchain.
#[test]
fn test_pingpongpan_xta_snapshot_from_fixture() {
    let fiducia = DEMO.project();
    let listing = DEMO.fixture("explore.sexp");
    let preprocessed = DEMO.fixture("pp.pnk");
    let contracts =
        contracts_from_explore(&fiducia, |_| Ok((listing.clone(), preprocessed.clone())))
            .expect("contracts load");

    let out = DEMO.temp("fixture.xml");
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
    DEMO.check_snapshot(&generated, "fixture");
    let _ = fs::remove_file(&out);
}

/// Without contracts the same calls fall back to the opaque encoding every
/// C import gets — the behaviour this demo exists to improve on (#262).
#[test]
fn test_without_contracts_calls_are_opaque() {
    let fiducia = DEMO.project();
    let out = DEMO.temp("opaque.xml");
    emit_with_contracts(&fiducia, &ContractTable::default(), out.to_str().unwrap()).expect("emit");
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

// ----- `CakeML`-gated ------------------------------------------------------

/// The captured listing still matches what the compiler produces, so the
/// cake-free tests above are checking today's format.
#[test]
fn test_explorer_fixture_is_current() {
    let Some(cake) = cake() else {
        eprintln!("CAKE_ML unset — skipping explorer fixture drift check");
        return;
    };
    let live = live_explore(&cake, &DEMO.fixture_path("pp.pnk"));
    assert_eq!(
        live.trim_end(),
        DEMO.fixture("explore.sexp").trim_end(),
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
    let out = DEMO.temp("cli.xml");
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .output()
        .expect("run fic");
    assert!(
        output.status.success(),
        "fic --emit=xta failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = fs::read_to_string(&out).expect("read generated model");
    DEMO.check_snapshot(&generated, "cli");

    // fic leaves the exact program it read contracts from for pancake2viper.
    let pp = DEMO.dir().join("build/gen/ping_pancake.pnk");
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
    assert_queries_hold(
        &verifyta,
        &DEMO.expected_xml(),
        &DEMO.dir().join("pingpongpan.q"),
        4,
    );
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
    let img = DEMO.temp("image.img");
    let output = Command::new(fic_bin())
        .args([
            DEMO.dir().to_str().unwrap(),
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
    let obj = DEMO.dir().join("build/ping_pnk.o");
    assert!(obj.is_file(), "expected {}", obj.display());
    let _ = fs::remove_file(&img);
}

/// A `.pnk` import without `CAKE_ML` (or `cake` on PATH) fails loudly at
/// `--emit=xta`, naming the variable — never silently emitting stubs.
#[test]
fn test_missing_cake_is_reported() {
    if cake_on_path() {
        eprintln!("`cake` is on PATH — skipping missing-toolchain test");
        return;
    }
    let out = DEMO.temp("nocake.xml");
    let output = Command::new(fic_bin())
        .args([DEMO.dir().to_str().unwrap(), "--emit=xta", "-o"])
        .arg(&out)
        .env_remove("CAKE_ML")
        .output()
        .expect("run fic");
    assert!(!output.status.success(), "expected failure without cake");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("CAKE_ML"), "{stderr}");
}

/// Every file the tests reference exists (a rename should fail here, not in
/// an assertion further down).
#[test]
fn test_fixtures_present() {
    for path in [
        DEMO.dir().join("pingpongpan.fis"),
        DEMO.dir().join("pingpong.pnk"),
        DEMO.dir().join("pingpong_ffi.c"),
        DEMO.dir().join("pingpongpan.q"),
        DEMO.fixture_path("pp.pnk"),
        DEMO.fixture_path("explore.sexp"),
    ] {
        assert!(path.is_file(), "missing {}", path.display());
    }
}
