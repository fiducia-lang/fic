//! The memory routines fic links into every PD (`filib/c/mem.c`) meet the
//! contracts of `filib/c/mem.h`: Frama-C's WP proves every goal, runtime
//! errors included, under its typed memory model. A project's C proves its
//! calls against those contracts, so this is where they stop being assumed.
//!
//! Runs where Frama-C and an SMT prover why3 knows of are (`$FRAMAC` or
//! `PATH`, `$WHY3CONFIG`): the Nix shell and the `tests` check.

use std::env;
use std::path::Path;
use std::process::Command;

/// WP's `Proved goals:  a / b` line.
fn proved(stdout: &str) -> Option<(usize, usize)> {
    let rest = stdout
        .lines()
        .find_map(|l| l.split("Proved goals:").nth(1))?;
    let mut parts = rest.split('/').map(|p| p.trim().parse::<usize>().ok());
    Some((parts.next()??, parts.next()??))
}

#[test]
fn the_memory_routines_meet_their_contracts() {
    let frama_c = env::var("FRAMAC").unwrap_or_else(|_| "frama-c".to_string());
    if env::var_os("WHY3CONFIG").is_none() || which::which(&frama_c).is_err() {
        eprintln!("SKIPPED: frama-c, or $WHY3CONFIG naming an SMT prover, not found");
        return;
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("filib/c/mem.c");
    // WP leaves a cache where it runs.
    let scratch = env::temp_dir().join(format!("fic-mem-proof-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let out = Command::new(&frama_c)
        .current_dir(&scratch)
        .args(["-wp", "-wp-rte", "-wp-prover", "z3", "-wp-timeout", "10"])
        .arg("-cpp-extra-args=-std=c17")
        .arg(&source)
        .output()
        .expect("frama-c runs");
    let _ = std::fs::remove_dir_all(&scratch);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "frama-c failed:\n{stdout}\n{stderr}");

    let (done, goals) = proved(&stdout).unwrap_or_else(|| panic!("no WP summary:\n{stdout}"));
    // Six functions; a contract or a loop dropped by mistake shows as a
    // count far below this.
    assert!(
        goals >= 90,
        "expected every routine's goals, got {goals}:\n{stdout}"
    );
    assert_eq!(done, goals, "unproved goals:\n{stdout}");
    for unproved in ["Unknown", "Timeout", "Failed"] {
        assert!(
            !stdout.contains(unproved),
            "a goal is {unproved}:\n{stdout}"
        );
    }
}
