//! Integration tests for the well-formedness checks (`wfcheck`). The CLI
//! tests check a fixture under `tests/wellformed/` via the `fic` CLI: a
//! finding is a warning, so the run still succeeds. The graph tests run the
//! front end on inline sources, build the graphs and check the notified one.

mod common;

use std::path::Path;
use std::process::Command;

use fic::ccfg::build;
use fic::foreign::ForeignModules;
use fic::frontend::{data_layer, front_end};
use fic::wfcheck::{check_graphs, check_protected};

use common::{fic_bin, project};

/// `fic --check <extra>` on `fixture`: whether it succeeded, and its stderr.
fn check_with(fixture: &str, extra: &[&str]) -> (bool, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/wellformed")
        .join(fixture);
    let out = Command::new(fic_bin())
        .args([dir.to_str().unwrap(), "--check"])
        .args(extra)
        .output()
        .unwrap_or_else(|e| panic!("failed to run fic on {fixture}: {e}"));
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn check(fixture: &str) -> (bool, String) {
    check_with(fixture, &[])
}

// ── Choices and receives, through the CLI ───────────────────────────

#[test]
fn a_partition_passes_without_a_warning() {
    let (ok, stderr) = check("clean");
    assert!(ok, "{stderr}");
    assert!(stderr.contains("guarded choices"), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
}

#[test]
fn overlapping_branches_warn_and_the_build_goes_on() {
    let (ok, stderr) = check("bad");
    assert!(ok, "a finding is a warning, not an error:\n{stderr}");
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(stderr.contains("can both be enabled"), "{stderr}");
    assert!(stderr.contains("process `Pick`"), "{stderr}");
}

#[test]
fn two_head_receives_on_one_irq_warn_and_the_build_goes_on() {
    let (ok, stderr) = check("same-irq");
    assert!(ok, "a finding is a warning, not an error:\n{stderr}");
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(
        stderr.contains("two branches of the notified head receive on `irq?5`"),
        "{stderr}"
    );
}

// ── The notified graph ──────────────────────────────────────────────

/// The variables and events the fixtures use.
const DECLS: &str = "g: bool; h: bool; b: bool; x: int32; u: uint8;\n\
    evt a: {}\nevt b: {}\nevt e: {}\nevt poll: {}\nevt fwd: {}\n";

/// `q` sends on both channels; `p` receives.
const PD: &str = "const LIMIT: int32 = 4;\nProtectionDomain p(100);\nProtectionDomain q(101);\n\
    Chan c = q --> p;\nChan d = q --> p;";

const INIT: &str = "@bind(microkit.init) proc Init() { Skip; }\n";

/// The graph findings on program `p`, as diagnostics. `q` has the least
/// program, whose head is `Skip`: its own finding, left out.
fn graph_findings(fi: &str) -> Vec<(String, Option<String>)> {
    graph_findings_in(PD, fi)
}

/// [`graph_findings`] on the system `pd`.
fn graph_findings_in(pd: &str, fi: &str) -> Vec<(String, Option<String>)> {
    let rawast = project(pd, &[("p", fi)]);
    let (env, tenv) = data_layer(&rawast).expect("data layer");
    let tast = front_end(&rawast, &mut ForeignModules::new(), env, tenv).expect("front end");
    let system = build(&tast).expect("graphs");
    match check_graphs(&tast, &system) {
        Ok(()) => Vec::new(),
        Err(found) => found
            .0
            .iter()
            .filter(|d| d.filename() != Some("q.fi"))
            .map(|d| (d.message().to_owned(), d.filename().map(str::to_owned)))
            .collect(),
    }
}

/// The findings' messages on program `p`.
fn messages(fi: &str) -> Vec<String> {
    graph_findings(fi).into_iter().map(|(m, _)| m).collect()
}

/// The findings on `T { body }`, reached after the head, as messages.
fn findings_with(decls: &str, body: &str) -> Vec<String> {
    messages(&format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> T(); }}\n\
         proc T() {{ {body} }}\n{decls}"
    ))
}

fn findings(body: &str) -> Vec<String> {
    findings_with(DECLS, body)
}

/// The findings on `Notified { body }`, the head itself, as messages. `H`
/// receives on both channels; `Pick` has two overlapping branches.
fn at_head(body: &str) -> Vec<String> {
    messages(&format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\n\
         proc H() {{ c? -> Skip [] d? -> Skip; }}\n\
         proc Pick() {{ [g] a -> Skip [] [h] e -> Skip default Skip; }}\n{DECLS}"
    ))
}

// ── Ring tests: a join at the head, a take off it ───────────────────

/// `q` sends on two rings and a signal; `p` receives, and calls `q`.
const RINGS: &str = "MemoryRegion ra(0x1000);\nMemoryRegion rb(0x1000);\n\
    ProtectionDomain p(100);\nProtectionDomain q(101);\n\
    Chan m = q --> p via ra<uint8>;\nChan n = q --> p via rb<uint8>;\n\
    Chan c = q --> p;\nSync Chan k = p --> q;";

/// The findings on `p`, whose `Notified` and helpers are `fi`, on [`RINGS`].
fn ring_findings(fi: &str) -> Vec<String> {
    graph_findings_in(
        RINGS,
        &format!("{INIT}@bind(microkit.notified) {fi}\n{DECLS}"),
    )
    .into_iter()
    .map(|(m, _)| m)
    .collect()
}

#[test]
fn a_join_at_the_head_passes() {
    for fi in [
        "proc Notified() { [m.ready && n.ready] m?v -> n?w -> Notified(); }",
        "proc Notified() { [n.ready && m.ready] m?v -> n?w -> e -> Notified(); }",
        "proc Notified() { [m.ready] m?v -> Notified(); }",
        "proc Notified() { [m.ready && n.ready] m?v -> n?w -> Notified() [] c? -> Notified(); }",
    ] {
        assert_eq!(ring_findings(fi), Vec::<String>::new(), "{fi}");
    }
}

#[test]
fn a_guarded_head_receive_that_is_no_join_warns() {
    for (fi, why) in [
        (
            "proc Notified() { [m.ready && g] m?v -> Notified(); }",
            "its guard is more than `ready`s joined by `&&`",
        ),
        (
            "proc Notified() { [n.ready] m?v -> Notified(); }",
            "its guard does not test the ring it receives on",
        ),
        (
            "proc Notified() { [m.ready && n.ready] m?v -> Notified(); }",
            "it tests `n` and does not take from it next",
        ),
        (
            "proc Notified() { [m.ready && n.ready] m?v -> e -> n?w -> Notified(); }",
            "it tests `n` and does not take from it next",
        ),
    ] {
        let found = ring_findings(fi);
        assert!(
            found
                .iter()
                .any(|m| m.contains("is not a join") && m.contains(why)),
            "{fi}: {found:?}"
        );
    }
    // A guard that reads no ring is the old finding.
    let found = ring_findings("proc Notified() { [g] m?v -> Notified(); }");
    assert!(found[0].contains("is not receive-headed"), "{found:?}");
}

#[test]
fn a_ring_is_in_one_head_branch() {
    let found = ring_findings(
        "proc Notified() { [m.ready && n.ready] m?v -> n?w -> Notified() [] n?z -> Notified(); }",
    );
    assert!(
        found
            .iter()
            .any(|m| m.contains("two branches of the notified head receive on `n?`")),
        "{found:?}"
    );
}

#[test]
fn a_take_off_the_head_passes() {
    for fi in [
        "proc Notified() { m?v -> T(); }\n\
         proc T() { [n.ready] n?w -> Notified() [] [!n.ready] e -> Notified(); }",
        "proc Notified() { m?v -> ([n.ready] n?w -> Notified() default e -> Notified()); }",
        "proc Notified() { c? -> T(); }\n\
         proc T() { [m.ready && n.ready] m?v -> n?w -> Notified() \
                 [] [!(m.ready && n.ready)] e -> Notified(); }",
    ] {
        assert_eq!(ring_findings(fi), Vec::<String>::new(), "{fi}");
    }
}

/// A take is a receive: a `notified` whose only receives are takes waits
/// nowhere, so it is not receive-headed. Nothing would ask for the
/// notification that runs it, and a value could sit in its ring for ever.
#[test]
fn a_notified_whose_only_receives_are_takes_is_not_receive_headed() {
    for fi in [
        "proc Notified() { e -> T(); }\n\
         proc T() { [m.ready] m?v -> Skip [] [!m.ready] Skip; }",
        "proc Notified() { e -> ([m.ready] m?v -> Notified() default Skip); }",
    ] {
        let found = ring_findings(fi);
        assert_eq!(found.len(), 1, "{fi}: {found:?}");
        assert!(
            found[0].contains("is not receive-headed"),
            "{fi}: {found:?}"
        );
    }
}

/// One test promises one value; a test of another ring promises none.
#[test]
fn a_receive_off_the_head_that_no_test_promised_warns() {
    for fi in [
        "proc Notified() { m?v -> T(); }\n\
         proc T() { [n.ready] n?w -> n?z -> Notified() [] [!n.ready] e -> Notified(); }",
        "proc Notified() { c? -> T(); }\n\
         proc T() { [m.ready] n?w -> Notified() [] [!m.ready] e -> Notified(); }",
    ] {
        let found = ring_findings(fi);
        assert_eq!(
            found
                .iter()
                .filter(|m| m.contains("outside the head of the notified body"))
                .count(),
            1,
            "{fi}: {found:?}"
        );
    }
}

#[test]
fn a_ring_test_on_a_call_warns() {
    let found = ring_findings(
        "proc Notified() { c? -> T(); }\n\
         proc T() { [!m.ready] k! -> Notified() [] [m.ready] m?v -> Notified(); }",
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("a ring test guards the call `k!`"),
        "{found:?}"
    );
}

#[test]
fn notified_must_be_receive_headed() {
    for body in [
        "a -> c? -> Notified();",
        "[g] c? -> Notified();",
        "c? -> Notified() default Skip;",
        "Step(); c? -> Notified();",
    ] {
        let found = graph_findings(&format!(
            "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\n\
             proc Step() {{ a -> Skip; }}\n{DECLS}"
        ));
        let (message, file) = &found[0];
        assert!(
            message.contains("`Notified` bound to `microkit.notified` is not receive-headed"),
            "{body}: {found:?}"
        );
        assert_eq!(file.as_deref(), Some("p.fi"));
    }
    for body in [
        "c? -> Notified();",
        "y: int; c? -> Notified();",
        "c? -> a -> Skip [] d? -> Skip; Notified();",
        "Loop();",
        "irq?7 -> Notified();",
        // A notified that never receives needs no receive at its head.
        "Skip;",
        "a -> Skip;",
    ] {
        assert_eq!(
            messages(&format!(
                "{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\n\
                 proc Loop() {{ c? -> Loop(); }}\n{DECLS}"
            )),
            Vec::<String>::new(),
            "{body}"
        );
    }
}

#[test]
fn a_guarded_helper_at_the_head_is_not_receive_headed() {
    // The guards move `H`'s receives off `init`.
    let found = at_head("[g] H() [] [!g] H();");
    assert!(found[0].contains("is not receive-headed"), "{found:?}");
    assert_eq!(
        found
            .iter()
            .filter(|m| m.contains("outside the head of the notified body"))
            .count(),
        2,
        "{found:?}"
    );
}

#[test]
fn init_and_an_unreferenced_process_are_not_checked() {
    let fi = format!(
        "@bind(microkit.init) proc Init() {{ [g] a -> Skip [] [h] a -> Skip default Skip; }}\n\
         @bind(microkit.notified) proc Notified() {{ c? -> Skip; }}\n\
         proc Alone() {{ [g] a -> Skip [] [h] a -> Skip default Skip; }}\n{DECLS}"
    );
    assert_eq!(messages(&fi), Vec::<String>::new());
    // Referenced, the same choice is found.
    assert_eq!(
        messages(&fi.replace("c? -> Skip", "c? -> Alone()")).len(),
        1
    );
}

#[test]
fn guarded_choices_are_clean() {
    for body in [
        // The diode's shape.
        "[g && !h] a -> Skip [] [g && h] e -> Skip default Skip;",
        "[g] a -> Skip [] [!g] e -> Skip;",
        "[g] a -> Skip [] [!g] a -> Skip;",
        "[x >= 0] a -> Skip [] [x < 0] e -> Skip;",
        "[x > 3] a -> Skip [] [x <= 3] a -> Skip;",
        "[3 < x] a -> Skip [] [x <= 3] e -> Skip;",
        "[x == 1] a -> Skip [] [x == 2] a -> Skip default Skip;",
        "[x == 1] a -> Skip [] [x != 1] a -> Skip;",
        // A guarded branch with no event races with nothing.
        "[g] a -> Skip [] [!g] Skip;",
        "[g] a -> Skip [] [!g] T();",
        // Nested, judged as flattened.
        "[g] ([h] a -> Skip [] [!h] e -> Skip) [] [!g] a -> Skip;",
        // `u < 0` never holds of an unsigned value.
        "[u < 0] a -> Skip [] [g] a -> Skip default Skip;",
        // A guard with a `default` is a choice.
        "[g] a -> Skip default Skip;",
    ] {
        assert_eq!(findings(body), Vec::<String>::new(), "{body}");
    }
}

#[test]
fn a_const_is_its_value() {
    assert_eq!(
        findings("[x < LIMIT] a -> Skip [] [x >= LIMIT] e -> Skip;"),
        Vec::<String>::new()
    );
    let found = findings("[x == LIMIT] a -> Skip [] [x == 4] e -> Skip default Skip;");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("can both be enabled"), "{found:?}");
}

#[test]
fn overlapping_branches_are_found() {
    for (body, atoms) in [
        ("[g] a -> Skip [] [h] a -> Skip default Skip;", "g and h"),
        // Different events are compared too.
        ("[g] a -> Skip [] [h] e -> Skip default Skip;", "g and h"),
        ("[x < 5] a -> Skip [] [x > 3] a -> Skip default Skip;", "x"),
        // Nested: `g && h` and `h`.
        (
            "[g] ([h] a -> Skip [] [!h] e -> Skip) [] [h] a -> Skip default Skip;",
            "g and h",
        ),
    ] {
        let found = findings(body);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].contains("two branches can both be enabled"),
            "{body}: {found:?}"
        );
        assert!(found[0].contains(atoms), "{body}: {found:?}");
        assert!(found[0].starts_with("process `T`"), "{found:?}");
    }
}

#[test]
fn a_helper_flattened_twice_reports_once() {
    let found = at_head("c? -> Pick() [] d? -> Pick();");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("process `Pick`"), "{found:?}");
    // One choice written twice is two findings.
    let twice = "[g] a -> Skip [] [h] a -> Skip default Skip;";
    assert_eq!(findings(&format!("{twice} {twice}")).len(), 2);
}

#[test]
fn an_unguarded_branch_is_found() {
    for body in [
        "[g] a -> Skip [] e -> Skip;",
        "a -> Skip [] [g] e -> Skip default Skip;",
        "[g] a -> Skip [] T() default Skip;",
    ] {
        let found = findings(body);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].contains("a branch with no guard"),
            "{body}: {found:?}"
        );
    }
}

#[test]
fn a_choice_that_can_fall_through_is_found() {
    for body in [
        "[g && h] a -> Skip [] [!g] e -> Skip;",
        "[x == 1] a -> Skip [] [x == 2] e -> Skip;",
        // A guard outside a choice.
        "[g] a -> Skip;",
        "a -> Skip; [x == 1] e -> Skip;",
    ] {
        let found = findings(body);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].contains("no branch is enabled"),
            "{body}: {found:?}"
        );
    }
}

#[test]
fn a_receive_outside_the_head_is_found() {
    for body in [
        "[g] c? -> Skip default a -> Skip;",
        "[g] c? -> Skip [] [!g] a -> Skip;",
        "a -> c? -> Skip;",
        "irq?5 -> Skip;",
    ] {
        let found = findings(body);
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].contains("outside the head of the notified body"),
            "{body}: {found:?}"
        );
    }
    // After the head's own receive.
    let found = at_head("c? -> d? -> Skip;");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("(`d?…`)"), "{found:?}");
    // A helper reached after the head: its two receives, and its choice's
    // two unguarded branches.
    let found = at_head("c? -> a -> H();");
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        found
            .iter()
            .filter(|m| m.contains("outside the head of the notified body"))
            .count(),
        2
    );
}

/// A buffered receive off the head is a finding, and says what it costs.
#[test]
fn a_buffered_receive_off_the_head_is_found() {
    let pd = "struct V { n: uint32; }\nMemoryRegion r(0x1000);\n\
        ProtectionDomain p(100);\nProtectionDomain q(101);\n\
        Chan c = q --> p;\nChan d = q --> p via r<V>;";
    let fi = |body: &str| {
        format!("{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\n{DECLS}")
    };
    let found = graph_findings_in(pd, &fi("c? -> d?v -> Notified();"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.contains("(`d?…`)"), "{found:?}");
    assert!(
        found[0]
            .0
            .contains("outside the deadlock freedom fic guarantees"),
        "{found:?}"
    );
    let found = graph_findings_in(pd, &fi("d?v -> c? -> Notified();"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].0.contains("(`c?…`)"), "{found:?}");
}

/// No receive at the head carries a guard: a false guard leaves the PD
/// asleep with a message queued.
#[test]
fn no_receive_is_guarded_at_the_head() {
    let pd = "struct V { n: uint32; }\nMemoryRegion r(0x1000);\n\
        ProtectionDomain p(100);\nProtectionDomain q(101);\n\
        Chan c = q --> p;\nChan d = q --> p via r<V>;";
    let fi = |body: &str| {
        format!("{INIT}@bind(microkit.notified) proc Notified() {{ {body} }}\n{DECLS}")
    };
    for body in [
        "[g] d?v -> Notified() [] c? -> Notified();",
        "d?v -> Notified() [] [g] c? -> Notified();",
    ] {
        let found = graph_findings_in(pd, &fi(body));
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert!(
            found[0].0.contains("is not receive-headed"),
            "{body}: {found:?}"
        );
    }
    let found = graph_findings_in(pd, &fi("d?v -> Notified() [] c? -> Notified();"));
    assert!(found.is_empty(), "{found:?}");
}

/// A receive beside a `default` is off the head and a branch with no guard,
/// on a buffered channel as on a signal one.
#[test]
fn a_receive_beside_a_default_is_off_the_head() {
    let pd = "struct V { n: uint32; }\nMemoryRegion r(0x1000);\n\
        ProtectionDomain p(100);\nProtectionDomain q(101);\n\
        Chan c = q --> p;\nChan d = q --> p via r<V>;";
    let fi = |body: &str| {
        format!(
            "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> T(); }}\n\
             proc T() {{ {body} }}\n{DECLS}"
        )
    };
    for body in [
        "d?v -> Notified() default a -> Notified();",
        "c? -> Notified() default a -> Notified();",
    ] {
        let found = graph_findings_in(pd, &fi(body));
        for what in ["outside the head", "a branch with no guard"] {
            assert!(
                found.iter().any(|(m, _)| m.contains(what)),
                "{body}: {what}: {found:?}"
            );
        }
    }
}

#[test]
fn the_head_receives_once_per_channel() {
    for (body, on) in [
        ("c? -> a -> Skip [] c? -> e -> Skip;", "`c?`"),
        ("irq?5 -> Skip [] irq?5 -> Skip;", "`irq?5`"),
        // Through a call: `H` receives on `c` and `d`.
        ("c? -> Skip [] H();", "`c?`"),
    ] {
        let found = at_head(body);
        let twice = format!("two branches of the notified head receive on {on}");
        assert_eq!(
            found.iter().filter(|m| m.contains(&twice)).count(),
            1,
            "{body}: {found:?}"
        );
    }
    for body in [
        "c? -> Skip [] d? -> Skip;",
        "H();",
        "irq?5 -> Skip [] irq?6 -> Skip;",
    ] {
        assert_eq!(at_head(body), Vec::<String>::new(), "{body}");
    }
}

/// A branch of the head that is a call merges the called process's
/// receives into the head, but a branch of a choice begins with an event or
/// a guard (`choicesLead`).
#[test]
fn a_call_as_a_branch_of_the_head_is_found() {
    let found = at_head("c? -> Skip [] H();");
    assert!(
        found
            .iter()
            .any(|m| m.contains("a branch of the head that is a call")),
        "{found:?}"
    );
    // A call that is the whole head is not a branch.
    assert_eq!(at_head("H();"), Vec::<String>::new());
}

/// A choice after a `;` in a guarded branch is checked on its own guards,
/// in every state, not only where the enclosing guard holds.
#[test]
fn a_choice_in_a_guarded_branch_is_checked_on_its_own_guards() {
    let nested = |inner: &str| {
        findings(&format!(
            "[b] (({inner}) ; poll -> Skip) [] [!b] fwd -> Skip;"
        ))
    };
    // Apart where `b` holds, both enabled when `g` and not `b`.
    let found = nested("[g] a -> Skip [] [!g || !b] e -> Skip");
    assert!(
        found
            .iter()
            .any(|m| m.contains("two branches can both be enabled")),
        "{found:?}"
    );
    // Exhaustive where `b` holds, none enabled when `g` and not `b`.
    let found = nested("[g && b] a -> Skip [] [!g] e -> Skip");
    assert!(
        found.iter().any(|m| m.contains("no branch is enabled")),
        "{found:?}"
    );
    assert_eq!(
        nested("[g] a -> Skip [] [!g] e -> Skip"),
        Vec::<String>::new()
    );
    // Nested directly, with no `;` between, the two are one choice.
    assert_eq!(
        findings("[b] ([g] a -> Skip [] [!g] e -> Skip) [] [!b] fwd -> Skip;"),
        Vec::<String>::new()
    );
}

/// A call as a branch off the head is a branch with no guard.
#[test]
fn a_call_as_an_unguarded_branch_is_found() {
    let found = messages(&format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> T(); }}\n\
         proc T() {{ [g] a -> Skip [] S(); }}\nproc S() {{ e -> Skip; }}\n{DECLS}"
    ));
    assert!(
        found.iter().any(|m| m.contains("a branch with no guard")),
        "{found:?}"
    );
}

/// Two receives on different channels are apart whatever their guards; off
/// the head they are still receives outside it.
#[test]
fn receives_on_different_channels_are_apart() {
    let found = findings("[g] c? -> Skip [] [g] d? -> Skip [] [!g] a -> Skip;");
    assert!(
        !found.iter().any(|m| m.contains("can both be enabled")),
        "{found:?}"
    );
    assert_eq!(
        found
            .iter()
            .filter(|m| m.contains("outside the head of the notified body"))
            .count(),
        2,
        "{found:?}"
    );
}

#[test]
fn too_many_conditions_is_not_a_proof() {
    let vars: Vec<String> = (0..17).map(|i| format!("v{i}")).collect();
    let decls = format!("{}: bool;\nevt a: {{}}\n", vars.join(": bool; "));
    let guard = vars.join(" && ");
    let body = format!("[{guard}] a -> Skip [] [{guard}] a -> Skip default Skip;");
    let found = findings_with(&decls, &body);
    assert!(!found.is_empty(), "expected a diagnostic");
    assert!(
        found.iter().all(|m| m.contains("too many conditions")),
        "{found:?}"
    );
}

// ── Where a Sync channel is received ────────────────────────────────

/// `q` calls `p` on the `Sync` channels `s` and `t`, and notifies it on `c`.
const SYNC: &str = "ProtectionDomain p(100);\nProtectionDomain q(50);\n\
    Sync Chan s = q --> p;\nSync Chan t = q --> p;\nChan c = q --> p;";

/// [`check_protected`]'s messages on `p`, whose `notified` is `notified`
/// and whose `protected` is `protected`.
fn protected(notified: &str, protected: &str) -> Vec<String> {
    let fi = format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ {notified} }}\n\
         @bind(microkit.protected) proc Serve() {{ {protected} }}\n{DECLS}"
    );
    let rawast = project(SYNC, &[("p", &fi)]);
    let (env, tenv) = data_layer(&rawast).expect("data layer");
    let tast = front_end(&rawast, &mut ForeignModules::new(), env, tenv).expect("front end");
    let system = build(&tast).expect("graphs");
    match check_protected(&tast, &system) {
        Ok(()) => Vec::new(),
        Err(found) => found.0.iter().map(|d| d.message().to_owned()).collect(),
    }
}

#[test]
fn a_protected_head_of_sync_receives_passes() {
    for body in [
        "s? -> a -> Skip;",
        "s? -> Serve();",
        "s? -> a -> Skip [] t? -> e -> Skip;",
        "s? -> ([g] a -> Skip default e -> Skip);",
    ] {
        assert_eq!(
            protected("c? -> Notified();", body),
            Vec::<String>::new(),
            "{body}"
        );
    }
}

#[test]
fn protected_must_be_receive_headed_on_sync_channels() {
    for body in [
        "a -> s? -> Skip;",
        "[g] s? -> Skip;",
        "c? -> Skip;",
        "s? -> Skip [] a -> Skip;",
    ] {
        let found = protected("c? -> Notified();", body);
        assert!(
            found
                .iter()
                .any(|m| m.contains("`Serve` bound to `microkit.protected` is not receive-headed")),
            "{body}: {found:?}"
        );
    }
}

#[test]
fn protected_receives_each_sync_channel_once() {
    let found = protected("c? -> Notified();", "s? -> a -> Skip [] s? -> e -> Skip;");
    assert!(
        found
            .iter()
            .any(|m| m.contains("two branches of the protected head receive on `s?`")),
        "{found:?}"
    );
}

#[test]
fn protected_runs_to_completion() {
    for body in [
        "s? -> c? -> Skip;",
        "s? -> t? -> Skip;",
        "s? -> irq?5 -> Skip;",
    ] {
        let found = protected("c? -> Notified();", body);
        assert!(
            found
                .iter()
                .any(|m| m.contains("after the head of `microkit.protected`")),
            "{body}: {found:?}"
        );
    }
}

#[test]
fn a_sync_channel_is_received_only_in_protected() {
    let found = protected("s? -> Notified() [] c? -> Notified();", "t? -> Skip;");
    assert!(
        found
            .iter()
            .any(|m| m.contains("`s?` receives a `Sync` channel outside `microkit.protected`")),
        "{found:?}"
    );
}

/// `init` makes no protected call, as Lean's `Boot` (`syncFree`).
#[test]
fn init_does_not_call_on_a_sync_channel() {
    let p = format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> Notified(); }}\n\
         @bind(microkit.protected) proc Serve() {{ s? -> Skip [] t? -> Skip; }}\n"
    );
    let q = "@bind(microkit.init) proc Init() { s! -> Skip; }\n\
             @bind(microkit.notified) proc Notified() { t! -> c! -> Skip; }\n";
    let rawast = project(SYNC, &[("p", &p), ("q", q)]);
    let (env, tenv) = data_layer(&rawast).expect("data layer");
    let tast = front_end(&rawast, &mut ForeignModules::new(), env, tenv).expect("front end");
    let system = build(&tast).expect("graphs");
    let found: Vec<String> = match check_protected(&tast, &system) {
        Ok(()) => Vec::new(),
        Err(found) => found.0.iter().map(|d| d.message().to_owned()).collect(),
    };
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("`s!` calls on a `Sync` channel from `microkit.init`"),
        "{found:?}"
    );
}

/// [`check_graphs`]'s messages on `p`, whose `protected` is `s? -> T()`
/// and `T` is `body`: the guard rule after the protected head.
fn after_protected_head(body: &str) -> Vec<String> {
    let fi = format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> Notified(); }}\n\
         @bind(microkit.protected) proc Serve() {{ s? -> T(); }}\n\
         proc T() {{ {body} }}\n{DECLS}"
    );
    graph_findings_in(SYNC, &fi)
        .into_iter()
        .map(|(m, _)| m)
        .collect()
}

#[test]
fn guarded_choices_after_the_protected_head_are_clean() {
    for body in [
        "a -> Skip;",
        "[g] a -> Skip [] [!g] e -> Skip;",
        "[g] a -> Skip default e -> Skip;",
        "[x < 2] a -> Skip [] [x >= 2] e -> Skip;",
    ] {
        assert_eq!(after_protected_head(body), Vec::<String>::new(), "{body}");
    }
}

#[test]
fn the_guard_rule_holds_after_the_protected_head() {
    for (body, what) in [
        (
            "[g] a -> Skip [] [h] e -> Skip default Skip;",
            "two branches can both be enabled",
        ),
        (
            "[g] a -> Skip [] e -> Skip;",
            "a branch with no guard: outside the head",
        ),
        ("[g] a -> Skip [] [h] e -> Skip;", "no branch is enabled"),
        ("[g] a -> Skip;", "no branch is enabled"),
    ] {
        let found = after_protected_head(body);
        assert!(found.iter().any(|m| m.contains(what)), "{body}: {found:?}");
        assert!(
            found.iter().all(|m| m.starts_with("process `T`")),
            "{found:?}"
        );
    }
}

/// The head of `protected` is `protected.rs`'s: its unguarded receives are
/// not branches with no guard.
#[test]
fn the_protected_head_is_not_under_the_guard_rule() {
    let fi = format!(
        "{INIT}@bind(microkit.notified) proc Notified() {{ c? -> Notified(); }}\n\
         @bind(microkit.protected) proc Serve() {{ s? -> a -> Skip [] t? -> e -> Skip; }}\n{DECLS}"
    );
    assert_eq!(graph_findings_in(SYNC, &fi), Vec::new());
}

// ── The channel dependency graph (Wf2) ──────────────────────────────

/// A linear A→B→C chain is acyclic and compiles cleanly.
#[test]
fn wf2_acyclic_passes() {
    let (ok, stderr) = check("acyclic");
    assert!(ok, "expected the acyclic fixture to pass WF2:\n{stderr}");
    assert!(
        stderr.contains("Checked the channel dependency graph (WF2"),
        "expected the WF2 pass message:\n{stderr}"
    );
}

/// `fixture` warns of a WF2 cycle, and the run succeeds.
fn assert_warns(fixture: &str) {
    let (ok, stderr) = check(fixture);
    assert!(ok, "expected {fixture} to warn, not fail:\n{stderr}");
    assert!(
        stderr.contains("warning") && stderr.contains("WF2 violation"),
        "expected a WF2 warning:\n{stderr}"
    );
}

/// A bidirectional channel A <-> B is a 2-cycle: a warning.
#[test]
fn wf2_cycle_bidir_warns() {
    assert_warns("cycle-bidir");
}

/// A mixed sync+async 2-cycle is a warning (`WellFormed.lean`'s example).
#[test]
fn wf2_cycle_mixed_warns() {
    assert_warns("cycle-mixed");
}

/// A 3-PD cycle A→B→C→A is a warning.
#[test]
fn wf2_cycle_three_warns() {
    assert_warns("cycle-three");
}

/// `--allow-wf2-cycles` skips the check: no WF2 warning.
#[test]
fn wf2_allow_flag_suppresses_cycle_warning() {
    let (ok, stderr) = check_with("cycle-bidir", &["--allow-wf2-cycles"]);
    assert!(ok, "{stderr}");
    assert!(
        !stderr.contains("WF2"),
        "expected no WF2 diagnostic with --allow-wf2-cycles:\n{stderr}"
    );
}
