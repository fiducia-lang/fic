//! A ring worked by a Pancake file (`by "ring.pnk"`), on `demo/copier-pancake`:
//! fic accepts the demo with no warning and writes the ring's specification;
//! its model is that of the same program on filib's rings, and satisfies
//! the demo's queries; a ring file that touches its own specification is
//! rejected. And the two-ended step model (`filib/pnk/steps.xta`), which
//! says the steps the specification prescribes are the right ones.
//!
//! The queries need `verifyta` and skip without it. That `pancake2viper`
//! proves the ring file is `fire`'s test (`fire/src/pan2viper.rs`).

mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{fic_bin, manifest_dir, verify_in_verifyta, verifyta};

const DEMO: &str = "demo/copier-pancake";
const SOURCES: [&str; 5] = ["copier.fis", "virt.fi", "copy.fi", "client.fi", "ring.pnk"];

/// A copy of the demo's sources in a fresh temporary directory.
fn demo_copy(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("fic-pancake-ring-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp project");
    for file in SOURCES {
        fs::copy(manifest_dir().join(DEMO).join(file), dir.join(file)).expect("copy the demo");
    }
    dir
}

/// `fic <args> <dir>`: whether it succeeded, and its stderr, unstyled.
fn fic(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = Command::new(fic_bin())
        .arg(dir)
        .args(args)
        .output()
        .expect("run fic");
    let styled = String::from_utf8_lossy(&output.stderr);
    let mut stderr = String::new();
    let mut chars = styled.chars();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            chars.by_ref().find(|&c| c == 'm');
        } else {
            stderr.push(ch);
        }
    }
    (output.status.success(), stderr)
}

/// The model fic writes for the project at `dir`.
fn model(dir: &Path, tag: &str) -> String {
    let out = env::temp_dir().join(format!("fic-pancake-ring-{tag}-{}.xta", std::process::id()));
    let (ok, stderr) = fic(dir, &["--emit=xta", "--output", out.to_str().unwrap()]);
    assert!(ok, "{stderr}");
    let text = fs::read_to_string(&out).expect("the model");
    let _ = fs::remove_file(&out);
    text
}

/// `ring.pnk` in `dir`, its first `from` replaced by `to`.
fn edit_ring(dir: &Path, from: &str, to: &str) {
    let path = dir.join("ring.pnk");
    let text = fs::read_to_string(&path).expect("the ring file");
    assert!(text.contains(from), "{from}");
    fs::write(&path, text.replacen(from, to, 1)).expect("write the ring file");
}

/// Accepted as it stands: every WF rule, WF2's carried cycles among them,
/// with no warning and no `--allow-wf2-cycles`; and the specification is
/// written where `fire verify` reads it.
#[test]
fn the_demo_is_accepted_with_no_warning_and_its_specification_written() {
    let dir = demo_copy("accepted");
    let (ok, stderr) = fic(&dir, &["--check"]);
    assert!(ok, "{stderr}");
    assert_eq!(stderr.matches("warning:").count(), 0, "{stderr}");
    assert!(
        stderr.contains("to the rules of a ring file and wrote its contracts"),
        "{stderr}"
    );
    assert!(
        stderr.contains("WF2: no cycle but a carried cycle of rings"),
        "{stderr}"
    );
    let header = fs::read_to_string(dir.join("include/gen/ring.pnk")).expect("the contracts");
    assert!(
        header.contains("/* The rings worked by \"ring.pnk\". */"),
        "{header}"
    );
    // The four rings, a page each at both ends, from the first vaddr.
    assert!(
        header.contains("#define FIC_RINGS_LO 0x40000000"),
        "{header}"
    );
    assert!(
        header.contains("#define FIC_RINGS_HI 0x40004000"),
        "{header}"
    );
    let steps = fs::read_to_string(dir.join("include/gen/ring.vpr")).expect("the steps");
    assert!(steps.contains("method store_FIC_TAIL"), "{steps}");
    let _ = fs::remove_dir_all(&dir);
}

/// What works a ring is no part of the model: the demo's is, to the
/// character, that of the same program on filib's rings.
#[test]
fn the_model_is_that_of_the_same_program_on_filib_s_rings() {
    let pancake = demo_copy("model");
    let filib = demo_copy("model-filib");
    let fis = fs::read_to_string(filib.join("copier.fis")).expect("the .fis");
    assert_eq!(fis.matches(" by \"ring.pnk\";").count(), 4);
    fs::write(
        filib.join("copier.fis"),
        fis.replace(" by \"ring.pnk\";", ";"),
    )
    .unwrap();
    fs::remove_file(filib.join("ring.pnk")).unwrap();
    assert_eq!(model(&pancake, "by"), model(&filib, "filib"));
    // And with no ring file, no specification is left for `fire verify`.
    assert!(!filib.join("include/gen/ring.pnk").exists());
    let _ = fs::remove_dir_all(&pancake);
    let _ = fs::remove_dir_all(&filib);
}

/// The generated C works a `by` ring through the ring file's functions,
/// with the ring's address in that PD and its capacity, and through no call
/// of filib's: a send notifies when a request was claimed, a receive asks
/// and then takes, and the join's `ready`s ask.
#[test]
fn the_unit_calls_the_ring_file_s_functions_and_none_of_filib_s() {
    let dir = demo_copy("c");
    let out = dir.join("c");
    let (ok, stderr) = fic(&dir, &["--emit=c", "--output", out.to_str().unwrap()]);
    assert!(ok, "{stderr}");
    let copy = fs::read_to_string(out.join("copy.c")).expect("copy.c");
    for call in [
        // The join: both rings asked, then the first taken.
        "(fic_ring_ask(0x40000000ull, 2ull) != 0)",
        "(fic_ring_ask(0x40003000ull, 1ull) != 0)",
        "fic_pnk_recv(0x40000000ull, 2ull, &f, sizeof f)",
        // The take of the second, which stops the PD on an empty ring.
        "if (!fic_pnk_recv(0x40003000ull, 1ull, &c, sizeof c)) {\n",
        "fic_hang(); /* a take found its ring empty */",
        "(void)fic_pnk_send(cli_active, 0x40002000ull, 1ull, (uint64_t)fic_v);",
        "(void)fic_pnk_send(rx_free, 0x40001000ull, 2ull, (uint64_t)fic_v);",
        // Not filib's rings.
        "const struct fi_ring fic_rings[64] = {{0}};",
        // The Pancake runtime, set up before any call.
        "cml_main();",
    ] {
        assert!(copy.contains(call), "{call}:\n{copy}");
    }
    for filib in ["fi_send(", "fi_recv(", "fi_ready(", "fi_ready_or_ask("] {
        assert!(!copy.contains(filib), "{filib}:\n{copy}");
    }
    let _ = fs::remove_dir_all(&dir);
}

/// The demo's queries: no deadlock, no lost wake-up, the copier waits in
/// place, the buffers go round.
#[test]
fn the_demo_s_model_satisfies_its_queries() {
    let Some(verifyta) = verifyta() else {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping the copier-pancake queries");
        return;
    };
    let dir = demo_copy("queries");
    let queries = fs::read_to_string(manifest_dir().join(DEMO).join("spec/copier.q")).unwrap();
    let report = verify_in_verifyta(&verifyta, &model(&dir, "queries"), &queries);
    assert_eq!(
        report.matches("Formula is satisfied").count(),
        10,
        "{report}"
    );
    assert!(!report.contains("NOT satisfied"), "{report}");
    let _ = fs::remove_dir_all(&dir);
}

/// The file may not touch its own specification: fic's contracts as fic
/// writes them, nothing believed, no directive that could rewrite them.
#[test]
fn a_ring_file_that_touches_its_specification_is_rejected() {
    for (tag, from, to, why) in [
        (
            "contract",
            "/@ ensures FIC_RING_SEND_POST(q, cap, v) @/",
            "/@ ensures retval <= 2 @/",
            "`fic_ring_send` opens with fic's two contracts and no other",
        ),
        (
            "assume",
            "var head = 0;",
            "/@ assume false @/\n    var head = 0;",
            "`assume` in `fic_ring_send`: beside fic's two contracts a ring function may only `assert`",
        ),
        (
            "define",
            "#include \"gen/ring.pnk\"",
            "#include \"gen/ring.pnk\"\n#define FIC_S_FLAG 4",
            "a ring file's one directive is `#include \"gen/ring.pnk\"`",
        ),
    ] {
        let dir = demo_copy(tag);
        edit_ring(&dir, from, to);
        let (ok, stderr) = fic(&dir, &["--check"]);
        assert!(!ok, "{tag}: accepted");
        assert!(stderr.contains(why), "{tag}: {stderr}");
        assert!(stderr.contains("ring.pnk"), "{tag}: {stderr}");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// A ring's functions are fic's to call: a program that imports the ring
/// file could call `take` with no value seen.
#[test]
fn a_program_may_not_import_the_ring_file() {
    let dir = demo_copy("imported");
    let path = dir.join("client.fi");
    let client = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("import \"ring.pnk\" as ring;\n{client}")).unwrap();
    let (ok, stderr) = fic(&dir, &["--check"]);
    assert!(!ok, "accepted");
    assert!(
        stderr.contains(
            "by \"ring.pnk\": a program imports the file, but a ring's functions are fic's to call"
        ),
        "{stderr}"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// The step model with its two switches set.
fn steps(swap: bool, ask_first: bool) -> String {
    let model = fs::read_to_string(manifest_dir().join("filib/pnk/steps.xta")).expect("the model");
    for line in ["const bool SWAP = false;", "const bool ASK_FIRST = true;"] {
        assert!(model.contains(line), "{line}");
    }
    model
        .replace(
            "const bool SWAP = false;",
            &format!("const bool SWAP = {swap};"),
        )
        .replace(
            "const bool ASK_FIRST = true;",
            &format!("const bool ASK_FIRST = {ask_first};"),
        )
}

/// Two ends making the prescribed steps, interleaved at every load and
/// store: neither breaks what the other relies on, values come out in
/// order, and a receiver that parks after an ask that found the ring empty
/// is notified. For the flag claimed by a load and a store (Pancake) and by
/// one swap (filib's ring). With the request stored after the last look the
/// wake-up is lost, and the model says so.
#[test]
fn two_ends_making_the_steps_lose_no_value_and_no_wake_up() {
    let Some(verifyta) = verifyta() else {
        eprintln!("verifyta not found ($VERIFYTA or PATH) — skipping the ring's step model");
        return;
    };
    let queries = fs::read_to_string(manifest_dir().join("filib/pnk/steps.q")).expect("queries");
    for swap in [false, true] {
        let report = verify_in_verifyta(&verifyta, &steps(swap, true), &queries);
        assert_eq!(
            report.matches("Formula is satisfied").count(),
            6,
            "SWAP = {swap}: {report}"
        );
        assert!(!report.contains("NOT satisfied"), "SWAP = {swap}: {report}");
    }
    let report = verify_in_verifyta(&verifyta, &steps(false, false), &queries);
    assert_eq!(
        report.matches("Formula is NOT satisfied").count(),
        1,
        "the request after the last look: {report}"
    );
    assert_eq!(
        report.matches("Formula is satisfied").count(),
        5,
        "{report}"
    );
}
