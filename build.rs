//! Builds `filib`, fic's PD runtime, for the target every PD runs on, once
//! per build of fic: `microkit/runtime.rs` embeds the library (`FILIB`), so
//! an image build runs no Rust compiler.

use std::env;
use std::path::PathBuf;
use std::process::Command;

/// The Rust target a PD's runtime is built for.
const TARGET: &str = "aarch64-unknown-none";

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let src = root.join("filib/src");
    println!("cargo:rerun-if-changed={}", src.display());
    let lib = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo")).join("libfilib.a");
    // Cargo's compiler, so filib and fic come from the same toolchain.
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let built = Command::new(&rustc)
        .args(["--edition", "2021", "--crate-type", "staticlib"])
        .args(["--crate-name", "filib", "--target", TARGET])
        .args(["-C", "panic=abort"])
        // For size: about 1.5 KB of code in each PD, 2.3 KB at
        // `opt-level=2`; speed is moot, each byte a debug syscall.
        .args(["-C", "opt-level=z"])
        // `core` folded into filib's object, only what filib calls kept: a
        // third smaller, and fic embeds the library.
        .args(["-C", "lto"])
        .arg("-o")
        .arg(&lib)
        .arg(src.join("lib.rs"))
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", rustc.to_string_lossy()));
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(
        !stderr.contains("target may not be installed"),
        "building filib needs Rust's {TARGET} target: `rustup target add {TARGET}`"
    );
    assert!(built.status.success(), "failed to build filib:\n{stderr}");
}
