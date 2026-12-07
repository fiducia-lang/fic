//! Integration tests requiring external dependencies (compiled `fic` binary).
//!
//! CLI tests invoke `fic` via `CARGO_BIN_EXE_fic`. `test_emit_img`
//! additionally needs the `AArch64` cross toolchain (`GCC`/`LD` env vars)
//! and skips with a message where it isn't configured; every other test
//! only needs `MICROKIT_SDK`.
//!
//! Lower-pass tests live in `src/lower.rs` and run with `MICROKIT_SDK` set.
//!
//! Pure parser/validator logic lives in unit tests inside the respective
//! source modules (`parser/program.rs`, `parser/system.rs`, etc.).

use std::path::Path;
use std::process::Command;

/// Integration test: check a project directory via the CLI (front-end only)
#[test]
fn test_project_compile() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");

    let output = Command::new(bin)
        .args([dir.to_str().unwrap(), "--check"])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Parsed"), "Missing parse stage message");
    assert!(
        stderr.contains("Resolved mapping vaddrs"),
        "Missing layout stage message"
    );
    assert!(
        stderr.contains("Type-checked"),
        "Missing typecheck stage message"
    );
}

/// `--emit=rast`: the resolved AST, every reference an id.
#[test]
fn test_emit_rast_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([dir.to_str().unwrap(), "--emit", "rast"])
        .output()
        .expect("Failed to run fic");
    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("Output is not valid JSON");

    // `Chan o2d = eth_outer --> dd via eth_outer_output<Slot>`: PDs 0 → 1,
    // region 0, the buffer mapped at each end.
    let env = &json["env"];
    let o2d = &env["chans"][0];
    assert_eq!(o2d["name"], "o2d");
    assert_eq!(
        (&o2d["sender"]["pd"], &o2d["receiver"]["pd"]),
        (&0.into(), &1.into())
    );
    assert_eq!(o2d["buffer"]["region"], 0);
    // Each end's mapping is in the environment's mappings, in its PD.
    for (end, pd) in [("sender", 0), ("receiver", 1)] {
        let id = usize::try_from(o2d["buffer"][end].as_u64().expect("an id")).unwrap();
        let m = &env["mappings"][id];
        assert_eq!(
            (&m["name"], &m["region"], &m["pd"]),
            (&"eth_outer_output".into(), &0.into(), &pd.into())
        );
        assert!(m["vaddr"].is_u64());
    }
    // One program per PD, at the PD's id: `eth_outer`, `dd`, `eth_inner`
    // as the `.fis` declares them, whatever order the files sort in.
    let locals = env["locals"].as_array().expect("locals");
    let bodies = json["bodies"].as_array().expect("bodies");
    assert_eq!((locals.len(), bodies.len()), (3, 3));
    // The foreign functions the programs call, each once: its name and
    // signature; where it is stays in the foreign store.
    let ffis = env["ffis"].as_array().expect("ffis");
    assert!(!ffis.is_empty(), "expected a foreign function");
    assert!(ffis
        .iter()
        .all(|f| f["name"].is_string() && f["params"].is_array() && f.get("module").is_none()));
    for (id, (body, pd)) in bodies
        .iter()
        .zip(["eth_outer", "dd", "eth_inner"])
        .enumerate()
    {
        assert_eq!(env["pds"][id]["name"], pd);
        assert!(body["events"].is_array(), "{pd}: {body}");
    }
}

/// `--emit=ccfg`: per program its graphs, their guards and labels
/// `tast`'s nodes, each edge naming the process it was written in.
#[test]
fn test_emit_ccfg_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([dir.to_str().unwrap(), "--emit", "ccfg"])
        .output()
        .expect("Failed to run fic");
    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("Output is not valid JSON");
    // `eth_inner`, the third PD's program: `Init`, `ReportNic`, `Notified`,
    // `Deliver`, `DrainNic`.
    let edges = json["programs"][2]["notified"]["edges"]
        .as_array()
        .expect("edges");

    // `d2i?f`, written in `Notified`: its binder is `Notified`'s local.
    let recv = edges
        .iter()
        .find(|e| e["label"]["Event"]["Comm"]["Recv"].is_object())
        .expect("a receive");
    assert_eq!(recv["process"], 2);
    assert!(recv["label"]["Event"]["Comm"]["Recv"]["binder"].is_u64());

    // `send_frame.f`, written in `Deliver`: its carrier is `Deliver`'s
    // parameter.
    let comp = edges
        .iter()
        .find(|e| {
            e["label"]["Event"]["Comp"]["carriers"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
        })
        .expect("a computation with a carrier");
    assert_eq!(comp["process"], 3);
    assert_eq!(
        comp["label"]["Event"]["Comp"]["carriers"][0],
        serde_json::json!({ "Body": 0 })
    );
}

/// `--emit=tast`: the typed AST, every declaration typed, consts folded,
/// structs laid out.
#[test]
fn test_emit_tast_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([dir.to_str().unwrap(), "--emit", "tast"])
        .output()
        .expect("Failed to run fic");
    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("Output is not valid JSON");
    let tenv = &json["tenv"];

    // `struct Frame { len: uint16; origin: uint8; data: uint8[2048]; }`, C's
    // layout: 2051 bytes, padded to uint16's 2.
    let frame = &tenv["structs"][0];
    assert_eq!(frame["name"], "Frame");
    assert_eq!(frame["size"], 2052);
    let offsets: Vec<u64> = frame["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|f| f["offset"].as_u64().expect("offset"))
        .collect();
    assert_eq!(offsets, vec![0, 2, 3]);
    // `Chan o2d = eth_outer --> dd via eth_outer_output<Frame>`: Σ(o2d) =
    // Frame, eth_outer sending and dd receiving.
    let o2d = &tenv["chans"][0];
    assert_eq!(o2d["payload"], serde_json::json!({ "Struct": 0 }));
    // `o2d`'s ends, each with its Microkit id; the buffer maps itself at
    // each end.
    for (pd, end) in [("dd", "receiver"), ("eth_outer", "sender")] {
        let at = usize::try_from(o2d[end]["pd"].as_u64().expect("a pd")).unwrap();
        assert_eq!(tenv["pds"][at]["name"], pd);
        assert!(o2d[end]["id"].is_u64());
        let id = o2d["buffer"][end].as_u64().expect("an id");
        let m = &tenv["mappings"][usize::try_from(id).unwrap()];
        assert_eq!(m["name"], "eth_outer_output");
        assert!(m["vaddr"].is_u64());
    }
    // A program is at its PD's id, in both halves.
    let pds = tenv["pds"].as_array().expect("pds").len();
    assert_eq!(tenv["locals"].as_array().expect("locals").len(), pds);
    assert_eq!(json["bodies"].as_array().expect("bodies").len(), pds);
}

/// Integration test: --emit=ast on a project directory produces valid JSON
#[test]
fn test_emit_ast_json() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let bin = env!("CARGO_BIN_EXE_fic");

    let output = Command::new(bin)
        .args([dir.to_str().unwrap(), "--emit", "ast"])
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("Output is not valid JSON");

    assert!(
        json["system"]["protection_domains"].is_array(),
        "Missing 'system.protection_domains' array in AST JSON"
    );
    assert!(
        json["system"]["channels"].is_array(),
        "Missing 'system.channels' array in AST JSON"
    );
    assert!(
        json["programs"].is_array(),
        "Missing 'programs' array in AST JSON"
    );
    let programs = json["programs"].as_array().unwrap();
    assert!(!programs.is_empty(), "programs array is empty");

    // The virtio fixture (data-diode#4) is the reference's 3-PD topology
    // — eth_outer, dd, eth_inner — each driving its driver through events.
    // A program is at its PD's position.
    assert_eq!(programs.len(), 3, "datadiode declares three PDs");
    let pds = json["system"]["protection_domains"].as_array().unwrap();
    let programs: Vec<(&str, &serde_json::Value)> = pds
        .iter()
        .zip(programs)
        .map(|(pd, program)| (pd["name"].as_str().expect("a PD name"), program))
        .collect();
    let mut events_by_pd = std::collections::HashMap::<String, usize>::new();
    for (pd_name, entry) in &programs {
        let events = entry["events"]
            .as_array()
            .unwrap_or_else(|| panic!("program[{pd_name}].events must be an array"));
        events_by_pd.insert((*pd_name).to_string(), events.len());
    }
    let total_events: usize = events_by_pd.values().sum();
    assert!(
        total_events > 0,
        "expected at least one Event declaration across all PDs (events_by_pd: {events_by_pd:?})"
    );

    // dd has the `forward` event; eth_outer has `send_frame` (with a carrier).
    let dd_events = events_by_pd
        .get("dd")
        .copied()
        .expect("dd PD missing from programs");
    assert!(
        dd_events >= 1,
        "expected dd to declare at least one Event, got {dd_events}"
    );

    let program_of = |name: &str| {
        programs
            .iter()
            .find(|(pd, _)| *pd == name)
            .unwrap_or_else(|| panic!("{name} PD missing from programs"))
            .1
    };
    let dd_event_names: Vec<&str> = program_of("dd")["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert!(
        dd_event_names.contains(&"forward"),
        "expected dd to declare `forward` event; got {dd_event_names:?}"
    );

    let send_frame = program_of("eth_outer")["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"].as_str() == Some("send_frame"))
        .expect("expected eth_outer to declare `send_frame` event");
    let carriers = send_frame["carriers"]
        .as_array()
        .expect("send_frame.carriers must be an array");
    assert_eq!(
        carriers.len(),
        1,
        "send_frame should carry one parameter; got {carriers:?}"
    );
}

/// Integration test: image generation (fic's default mode) runs the full
/// pipeline — parse → resolve → layout → typecheck → WF2 → lower → C compile → pack.
///
/// Image generation invokes the `AArch64` cross-compiler via the `GCC` /
/// `LD` env vars (see CONTRIBUTING.md; `.cargo/config.toml` sets them for
/// local runs, the nix flake for CI). Skips — loudly — where the
/// toolchain isn't configured, so the test never fails on a machine
/// without it.
#[test]
fn test_emit_img() {
    build_image("demo/datadiode", &[]);
}

/// Pingpong's bidirectional channel is a WF2 cycle by design (its queries are
/// the deadlock authority), so the build bypasses WF2. Covers what the diode
/// does not: scalar sends with a traced value, a bare-channel receive binder,
/// the `.h` import form, and a `default` guard chain.
#[test]
fn test_emit_img_pingpong() {
    build_image("demo/pingpong", &["--allow-wf2-cycles"]);
}

/// The buffered-channel demo: the units call filib's channel calls
/// (`fi_send`, `fi_recv` by channel id) and the image links it, with the C
/// memory routines the ring copies through.
#[test]
fn test_emit_img_ring() {
    build_image("demo/ring", &[]);
    assert_c_memory_routines("demo/ring");
}

/// Minimal queues: the copier that waits in place, a join at its head,
/// builds and is accepted as it stands: no warning, and no
/// `--allow-wf2-cycles`, since each cycle of rings is carried.
#[test]
fn test_minimal_queues_in_place() {
    let project = "demo/minimal-queues-example/example-in-place";
    build_image(project, &[]);
    let stderr = check(&Path::new(env!("CARGO_MANIFEST_DIR")).join(project));
    assert_eq!(stderr.matches("warning:").count(), 0, "{stderr}");
}

/// Minimal queues: the copier that drops, a take off its head, likewise.
#[test]
fn test_minimal_queues_drop() {
    let project = "demo/minimal-queues-example/example-drop";
    build_image(project, &[]);
    let stderr = check(&Path::new(env!("CARGO_MANIFEST_DIR")).join(project));
    assert_eq!(stderr.matches("warning:").count(), 0, "{stderr}");
}

/// The in-place example with a `virt` that stops after six frames and keeps
/// the buffers that come home: the cycle of rx rings is no longer carried,
/// and fic says which PD stops passing on.
#[test]
fn test_minimal_queues_a_virt_that_keeps_its_buffers_is_not_carried() {
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/minimal-queues-example/example-in-place");
    let dir = std::env::temp_dir().join("fic_test_minimal_queues_finite_virt");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp project");
    for file in ["queues.fis", "copy.fi", "client.fi"] {
        std::fs::copy(from.join(file), dir.join(file)).expect("copy the example");
    }
    std::fs::write(
        dir.join("virt.fi"),
        "sent: uint8;
         home: uint8;
         evt first: sent = sent + 1;
         evt fill.|b: uint8|: sent = sent + 1;
         evt retire.|b: uint8|: home = home + 1;
         @bind(microkit.init)
         proc Init() { rx_active!0 -> first -> Rest(); }
         proc Rest() {
                 [sent < RX_BUFS] rx_active!sent -> first -> Rest()
              [] [sent >= RX_BUFS] Skip;
         }
         @bind(microkit.notified)
         proc Notified() { rx_free?b -> Refill(b); }
         proc Refill(b: uint8) {
                 [sent < 6] fill.b -> rx_active!b -> Notified()
              [] [sent >= 6] retire.b -> Notified();
         }",
    )
    .expect("write virt.fi");
    let stderr = check(&dir);
    assert!(
        stderr.contains(
            "this one is not: `virt` does not pass on: after `rx_free?` it can be back at its head without `rx_active!`"
        ),
        "{stderr}"
    );
    assert_eq!(stderr.matches("warning:").count(), 1, "{stderr}");
}

/// `fic --check <dir>`: its stderr, unstyled. The check succeeds: a finding
/// of the well-formedness checks is a warning.
fn check(dir: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([dir.to_str().unwrap(), "--check"])
        .output()
        .expect("Failed to run fic");
    // fic styles its diagnostics; drop the escapes (`ESC [ … m`).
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
    assert!(
        output.status.success(),
        "fic --check {}: {stderr}",
        dir.display()
    );
    stderr
}

/// The Pancake demo: each PD links a CakeML-compiled object beside its
/// generated C (#390). Needs `CAKE_ML` besides the cross toolchain.
#[test]
fn test_emit_img_pingpongpan() {
    if std::env::var("CAKE_ML").is_err() {
        eprintln!("test_emit_img (pingpongpan): SKIPPED — CAKE_ML not set");
        return;
    }
    build_image("demo/pingpongpan", &["--allow-wf2-cycles"]);
}

/// The copier with every ring worked by Pancake (`by "ring.pnk"`): each
/// PD links the CakeML-compiled ring file, though none imports Pancake.
/// Accepted as it stands, as the same program on filib's rings is.
#[test]
fn test_emit_img_copier_pancake() {
    if std::env::var("CAKE_ML").is_err() {
        eprintln!("test_emit_img (copier-pancake): SKIPPED — CAKE_ML not set");
        return;
    }
    let project = "demo/copier-pancake";
    build_image(project, &[]);
    let stderr = check(&Path::new(env!("CARGO_MANIFEST_DIR")).join(project));
    assert_eq!(stderr.matches("warning:").count(), 0, "{stderr}");
}

/// Without `CAKE_ML`, a Pancake project's image build fails naming what is
/// missing — not with a linker error about undefined exports. Runs wherever
/// the cross toolchain does, `cake` or not.
#[test]
fn test_emit_img_pancake_without_cake_ml_says_so() {
    if std::env::var("GCC").is_err() || std::env::var("LD").is_err() {
        eprintln!(
            "test_emit_img (no CAKE_ML): SKIPPED — GCC/LD cross-compiler env body_vars not set"
        );
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/pingpongpan");
    let img = std::env::temp_dir().join("fic_test_emit_img_no_cake.img");
    let output = Command::new(env!("CARGO_BIN_EXE_fic"))
        .args([
            dir.to_str().unwrap(),
            "--board",
            "qemu_virt_aarch64",
            "--build-profile",
            "debug",
            "--allow-wf2-cycles",
            "--output",
            img.to_str().unwrap(),
        ])
        .env_remove("CAKE_ML")
        .output()
        .expect("Failed to run fic");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "built without CAKE_ML: {stderr}");
    assert!(stderr.contains("set CAKE_ML"), "{stderr}");
    assert!(!img.exists());
}

/// fic names that C, Microkit or the generated unit already use — a C
/// keyword, an entry point, a channel's symbol, a `microkit_` name, a
/// constant, a local named like a global — compile once the C backend
/// renames them.
#[test]
fn test_emit_img_c_names() {
    build_image("tests/c_names", &["--allow-wf2-cycles"]);
}

/// A PD named `copy` imports `c/copy.h`, whose `c/copy.c` calls C's memory
/// routines: the PD's unit and the driver get separate objects, and filib
/// supplies the routines. `copy.c` also calls `c/helper.c`, which no `.fi`
/// imports: the project archive links it, and leaves out `c/unused.c`.
#[test]
fn test_emit_img_c_link() {
    build_image("tests/c_link", &[]);
    let (Ok(_), Ok(ld)) = (std::env::var("GCC"), std::env::var("LD")) else {
        return;
    };
    let nm = format!("{}nm", ld.strip_suffix("ld").expect("$LD is named `…ld`"));
    let elf = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/c_link/build/copy.elf");
    let output = Command::new(&nm)
        .arg(&elf)
        .output()
        .expect("failed to run nm");
    assert!(output.status.success(), "nm {} failed", elf.display());
    let symbols = String::from_utf8_lossy(&output.stdout);
    let defines = |name: &str| symbols.lines().any(|l| l.ends_with(&format!(" T {name}")));
    assert!(
        defines("fill"),
        "helper.c's `fill` is not linked:\n{symbols}"
    );
    assert!(
        !defines("unused_marker"),
        "unused.c is linked though nothing calls it"
    );
}

/// `client` calls `server` on a `Sync` channel: the send is a
/// protected-procedure call, which `server`'s `protected` process answers.
#[test]
fn test_emit_img_sync_call() {
    build_image("tests/sync_call", &[]);
}

/// A PD's memory routines are fic's C ones (`filib/c/mem.c`), not the weak
/// copies `compiler_builtins` puts in filib: each is a strong definition in
/// the PD's ELF, with `fi_memcpy_u8`, which only the C has, and none of
/// `compiler_builtins`' is linked beside it. `project` has been built; skips
/// with the toolchain, as the build did.
fn assert_c_memory_routines(project: &str) {
    let Ok(ld) = std::env::var("LD") else { return };
    if std::env::var("GCC").is_err() {
        return;
    }
    let nm = ld.strip_suffix("ld").expect("$LD is `…ld`").to_string() + "nm";
    let build = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(project)
        .join("build");
    let elf = std::fs::read_dir(&build)
        .unwrap()
        .filter_map(|e| Some(e.ok()?.path()))
        .find(|p| p.extension().is_some_and(|e| e == "elf"))
        .expect("a PD's ELF");
    let out = Command::new(&nm).arg(&elf).output().expect("nm runs");
    let symbols = String::from_utf8_lossy(&out.stdout);
    for routine in [
        "memcpy",
        "memmove",
        "memset",
        "memcmp",
        "bcmp",
        "fi_memcpy_u8",
    ] {
        assert!(
            symbols
                .lines()
                .any(|l| l.ends_with(&format!(" T {routine}"))),
            "{routine} is not a strong definition in {}:\n{symbols}",
            elf.display()
        );
        assert_eq!(
            symbols
                .lines()
                .filter(|l| l.split_whitespace().last() == Some(routine))
                .count(),
            1,
            "{routine} is defined more than once in {}:\n{symbols}",
            elf.display()
        );
    }
    // Its routines live in its `mem` module, whatever the mangling.
    let builtins: Vec<&str> = symbols
        .lines()
        .filter(|l| l.contains("compiler_builtins") && l.contains("3mem"))
        .collect();
    assert!(
        builtins.is_empty(),
        "compiler_builtins' memory routines are linked into {}:\n{}",
        elf.display(),
        builtins.join("\n")
    );
}

/// Build the project at `project` (relative to the crate) into an image with
/// the cross toolchain, or skip loudly when `GCC`/`LD` are unset.
fn build_image(project: &str, extra_args: &[&str]) {
    if std::env::var("GCC").is_err() || std::env::var("LD").is_err() {
        eprintln!(
            "test_emit_img ({project}): SKIPPED — GCC/LD cross-compiler env body_vars not set"
        );
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(project);
    let bin = env!("CARGO_BIN_EXE_fic");

    let tag = project.replace('/', "_");
    let img = std::env::temp_dir().join(format!("fic_test_emit_img_{tag}.img"));
    let output = Command::new(bin)
        .args([
            dir.to_str().unwrap(),
            "--board",
            "qemu_virt_aarch64",
            "--build-profile",
            "debug",
            "--output",
            img.to_str().unwrap(),
        ])
        .args(extra_args)
        .output()
        .expect("Failed to run fic");

    assert!(
        output.status.success(),
        "fic image generation exited with error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(img.exists(), "image file not written: {}", img.display());
    let _ = std::fs::remove_file(&img);
}
