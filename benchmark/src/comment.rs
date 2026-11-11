//! The PR's benchmark comment: main against the PR, per checkpoint, for the
//! image and for the verification. A figure a side lacks reads "—".

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::criterion::{self, size, time};
use crate::image::{self, Report};
use crate::verify;
use crate::{sloc, DEMO, MAIN_IMAGE, MAIN_LOG, MAIN_VERIFY, PR_IMAGE, PR_LOG, PR_VERIFY};

/// The IR checkpoints, the image, and the verifiers (Frama-C,
/// pancake2viper), which skip without Frama-C.
const ROWS: [&str; 7] = ["ast", "load", "rast", "tast", "ccfg", "gen_img", "contract"];

const VERIFY_ROWS: [(&str, &str, &str); 9] = [
    ("Contracts — result", "contracts", "result"),
    ("Contracts — functions proved", "contracts", "functions"),
    ("Contracts — functions assumed", "contracts", "assumed"),
    ("Contracts — functions external", "contracts", "external"),
    ("Proved goals", "contracts", "goals"),
    ("Deadlock — result", "model", "result"),
    ("Deadlock — states stored", "model", "states_stored"),
    ("Deadlock — states explored", "model", "states_explored"),
    ("Deadlock — CPU time (ms)", "model", "cpu_time_ms"),
];

#[allow(
    clippy::cast_precision_loss,
    reason = "SLOC and sizes are far below 2^52"
)]
fn delta(before: u64, after: u64) -> String {
    if before == 0 {
        return "—".into();
    }
    format!(
        "{:+.2}%",
        (after as f64 - before as f64) / before as f64 * 100.0
    )
}

fn or_dash(v: Option<String>) -> String {
    v.unwrap_or_else(|| "—".into())
}

/// One side's figures: criterion's times, the bench's heap peaks, and the
/// image as the `gen_img` row (its size in the heap column).
struct Side {
    time: BTreeMap<String, String>,
    heap: BTreeMap<String, u64>,
    image: Report,
}

fn side(times: impl Iterator<Item = (String, f64)>, log: &str, image: &str) -> Side {
    let mut s = Side {
        time: times.map(|(k, ns)| (k, time(ns))).collect(),
        heap: criterion::heap(&fs::read_to_string(log).unwrap_or_default()),
        image: image::read(image),
    };
    match &s.image {
        Report::Built(i) => {
            s.time
                .insert("gen_img".into(), format!("{:.2} s", i.build_s));
            s.heap.insert("gen_img".into(), i.img_bytes);
        }
        Report::Failed => {
            s.time.insert("gen_img".into(), "FAIL".into());
        }
        Report::Missing => {}
    }
    s
}

pub fn render(main_sloc: Option<usize>, run_url: &str) -> Result<String> {
    let checkpoints = criterion::read(Path::new("target/criterion"));
    let pr = side(
        checkpoints
            .iter()
            .filter_map(|(k, c)| Some((k.clone(), c.pr?))),
        PR_LOG,
        PR_IMAGE,
    );
    let main = side(
        checkpoints
            .iter()
            .filter_map(|(k, c)| Some((k.clone(), c.main?))),
        MAIN_LOG,
        MAIN_IMAGE,
    );
    let mut change: BTreeMap<String, String> = checkpoints
        .iter()
        .filter_map(|(k, c)| {
            let c = c.change.as_ref()?;
            let ns = if c.significant { "" } else { " (n.s.)" };
            Some((k.clone(), format!("{:+.4}%{ns}", c.mean * 100.0)))
        })
        .collect();
    if let (Report::Built(m), Report::Built(p)) = (&main.image, &pr.image) {
        let pct = (p.build_s - m.build_s) / m.build_s * 100.0;
        change.insert("gen_img".into(), format!("{pct:+.2}%"));
    }
    let pr_sloc = sloc::count(&["src"])?;

    let mut out = String::new();
    writeln!(out, "## Benchmark Results\n")?;
    writeln!(
        out,
        "> `ubuntu-latest` (Linux x86-64) · [workflow run]({run_url})\n"
    )?;
    writeln!(
        out,
        "| Metric | main | PR | Δ |\n| ------ | ---- | -- | - |"
    )?;
    writeln!(
        out,
        "| SLOC (excl. tests/comments) | {} | {pr_sloc} | {} |\n",
        or_dash(main_sloc.map(|n| n.to_string())),
        or_dash(main_sloc.map(|m| delta(m as u64, pr_sloc as u64))),
    )?;
    writeln!(
        out,
        "| Checkpoint | Time (main → PR) | Time Δ | Peak heap, `gen_img`: image size (main → PR) | Heap Δ |\n\
         | ---------- | ---------------- | ------ | ------------------------------------------- | ------ |"
    )?;
    for k in ROWS {
        let (hm, hp) = (main.heap.get(k).copied(), pr.heap.get(k).copied());
        writeln!(
            out,
            "| {k} | {} → {} | {} | {} → {} | {} |",
            or_dash(main.time.get(k).cloned()),
            or_dash(pr.time.get(k).cloned()),
            or_dash(change.get(k).cloned()),
            or_dash(hm.map(size)),
            or_dash(hp.map(size)),
            or_dash(hm.zip(hp).map(|(m, p)| delta(m, p))),
        )?;
    }
    writeln!(
        out,
        "\nTime is criterion's estimate for each run (its slope); Time Δ is \
         criterion's change in the *mean* against the saved `main` baseline — \
         the two statistics can move in opposite directions. *n.s.* marks a Δ \
         whose 95% interval includes 0. A `—` Δ is a checkpoint with no `main` \
         baseline yet. `gen_img` is the median wall time of three `fire build \
         demo/{DEMO}` runs — fic, the cross compiler, cake for Pancake sources, \
         the Microkit tool — and the size of the image it writes, `{DEMO}.img`; \
         `FAIL` is a build that did not complete (the job log has its tail)."
    )?;

    verification(&mut out)?;
    Ok(out)
}

/// The verification table, when either side ran `fire verify`.
fn verification(out: &mut String) -> Result<()> {
    let (vp, vm) = (verify::read(PR_VERIFY), verify::read(MAIN_VERIFY));
    if !(vp.is_empty() && vm.is_empty()) {
        let get = |r: &verify::Report, part: &str, key: &str| {
            or_dash(r.get(part).and_then(|f| f.get(key)).cloned())
        };
        writeln!(out, "\n### Verification\n")?;
        writeln!(
            out,
            "| Verification (`demo/{DEMO}`) | main | PR |\n| --------------------------------- | ---- | -- |"
        )?;
        for (label, part, key) in VERIFY_ROWS {
            writeln!(
                out,
                "| {label} | {} | {} |",
                get(&vm, part, key),
                get(&vp, part, key)
            )?;
        }
        writeln!(
            out,
            "\nBoth parts report the tools' own figures — Frama-C's functions and WP's \
             proved-goal count, verifyta's state counts — never wall clock, which \
             JVM startup makes swing ~78% run to run — from `fire verify -o`'s \
             report. A contract is the annotation on one function: *proved* \
             counts the functions whose contract WP proves on their body, \
             *assumed* those the project takes as given, *external* those fic \
             proves (its memory routines); `—` is none, or a `fire` from before \
             the count. A goal is one fact WP proves, and a contract takes \
             several. The deadlock rows are the `.q` file's first query, its \
             deadlock property. `SKIPPED` means the tool is not provisioned on \
             this runner."
        )?;
    }
    Ok(())
}
