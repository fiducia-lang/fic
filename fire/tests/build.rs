//! `fire build` end to end, on the demos that are expected to produce an image.
//!
//! `fic`'s own image path is covered by `tests/integration.rs::test_emit_img`.
//! This covers the layer above it: manifest parsing, source discovery, the
//! up-to-date check and the `fic` invocation.
//!
//! `fire` is a bin-only crate (its modules are private to the binary and it
//! does not depend on `fic`), so these tests drive the built executable rather
//! than calling in.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The data diode: two PDs, a `.h` import with a paired `.c` driver, and the
/// widest surface of any demo.
#[test]
fn builds_datadiode() {
    build_demo("datadiode");
}

/// The canonical demo: a bidirectional channel bypassing WF2, driven from the
/// manifest rather than a CLI flag.
#[test]
fn builds_pingpong() {
    build_demo("pingpong");
}

/// One PD on an IRQ, a `.h` import with two `.c` files behind it, one of
/// them inline assembly.
#[test]
fn builds_timer() {
    build_demo("timer");
}

/// Four PDs: buffered channels both ways, a `Sync` call, three IRQs.
#[test]
fn builds_ethernet() {
    build_demo("ethernet");
}

/// The Pancake demo: each PD's ELF links a CakeML-compiled object, so this
/// also needs `CAKE_ML`.
#[test]
fn builds_pingpongpan() {
    if std::env::var("CAKE_ML").is_err() {
        eprintln!("fire build (pingpongpan): SKIPPED — CAKE_ML not set");
        return;
    }
    build_demo("pingpongpan");
}

/// Build `demo/<demo>` through `fire`, or skip loudly when the environment
/// cannot support it. Mirrors `tests/integration.rs`'s `build_image`: a
/// missing cross toolchain is a skip, never a failure.
fn build_demo(demo: &str) {
    if std::env::var("GCC").is_err() || std::env::var("LD").is_err() {
        eprintln!("fire build ({demo}): SKIPPED — GCC/LD cross-compiler env vars not set");
        return;
    }

    // `cargo test -p fire` builds this crate's binary but not `fic`, which
    // lives in another package. Point `fire` at its sibling explicitly:
    // `find_fic`'s own `current_exe()` fallback looks next to the running
    // executable, and a test binary runs from `target/<profile>/deps/`.
    let Some(fic) = fic_binary() else {
        eprintln!("fire build ({demo}): SKIPPED — fic binary not built (run `cargo build`)");
        return;
    };

    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("fire/ has a parent")
        .join(format!("demo/{demo}"));

    // Per process: the temp dir is shared by every checkout and run on the
    // machine, and a stranger's newer image there reads as "up to date".
    let img =
        std::env::temp_dir().join(format!("fire_test_build_{demo}-{}.img", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_fire"))
        .arg("build")
        .arg(&dir)
        .arg("-o")
        .arg(&img)
        .env("FIRE_FIC", &fic)
        .output()
        .expect("failed to run fire");

    assert!(
        output.status.success(),
        "fire build ({demo}) exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // A non-zero exit is the primary signal, but assert the artefact too: a
    // manifest that resolves and a `fic` that succeeds still leave nothing
    // behind if the output path is wrong.
    assert!(
        img.exists(),
        "fire build ({demo}) wrote no image at {}: {}",
        img.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&img);
}

/// The `fic` executable beside this crate's own, if it has been built.
fn fic_binary() -> Option<PathBuf> {
    let fic = Path::new(env!("CARGO_BIN_EXE_fire")).with_file_name("fic");
    fic.exists().then_some(fic)
}
