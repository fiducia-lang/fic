//! A buffered channel in the UPPAAL model (#355): its queue, the send and
//! receive edges, a receiver's park and wake, and a contract's ranged
//! result chosen on the edge.

mod common;

use std::path::Path;
use std::process::Command;

use fic::ccfg::build as build_ccfg;
use fic::foreign::contract::ContractTable;
use fic::foreign::ForeignModules;
use fic::rast::{build as build_rast, build_data};
use fic::tast::{build as build_tast, build_data as type_data};
use fic::xta_backend::model::transpile;
use fic::xta_backend::xta::{Nta, Template};

use common::{accepted, fic_bin, load_in_verifyta, project, verifyta};

/// `tx` sends one value on `c`; `rx` takes each one.
const FIS: &str = "
        MemoryRegion r(0x1000);
        ProtectionDomain tx(100);
        ProtectionDomain rx(101);
        Chan c = tx --> rx via r<uint64>;
        System = tx ||| rx;
    ";

const TX: &str = "
        @bind(microkit.init)
        proc Init() { c!1 -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";

const RX: &str = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { c?v -> Notified(); }
    ";

fn model(fis: &str) -> Nta {
    model_of(fis, TX, RX)
}

fn model_of(fis: &str, tx: &str, rx: &str) -> Nta {
    let rawast = project(fis, &[("tx", tx), ("rx", rx)]);
    let (env, _) = build_data(&rawast).expect("data layer resolves");
    let (tenv, _) = type_data(&env).expect("data layer types");
    let (rast, _) = build_rast(&rawast, env, &mut ForeignModules::new()).expect("rast builds");
    let (tast, _) = build_tast(rast, tenv).expect("tast builds");
    let ccfg = build_ccfg(&tast).expect("builds the ccfg");
    transpile(&tast, &ccfg, &ContractTable::default())
}

fn template<'a>(nta: &'a Nta, name: &str) -> &'a Template {
    nta.templates.iter().find(|t| t.name == name).unwrap()
}

/// Each transition as `guard | update`.
fn labels(t: &Template) -> Vec<String> {
    t.transitions
        .iter()
        .map(|t| {
            format!(
                "{} | {}",
                t.guard.as_deref().unwrap_or(""),
                t.update.as_deref().unwrap_or("")
            )
        })
        .collect()
}

#[test]
fn a_buffered_channel_is_a_queue_capped_at_three() {
    let text = model(FIS).to_string();
    assert!(text.contains("} queue;"), "{text}");
    assert!(text.contains("queue q_c = { 0, false, 3 };"), "{text}");
    // Its values beside it, head first.
    assert!(text.contains("int q_c_val[3];"), "{text}");
    assert!(text.contains("bool pend_c;"), "{text}");
    // A ring declared smaller keeps its capacity.
    let small = model(&FIS.replace("r<uint64>", "r<uint64, 2>")).to_string();
    assert!(small.contains("queue q_c = { 0, false, 2 };"), "{small}");
}

#[test]
fn a_send_is_send_or_loss_and_claims_the_request() {
    let nta = model(FIS);
    let tx = labels(template(&nta, "Tx"));
    assert!(tx.contains(&"q_c.length < q_c.capacity | q_c_val[q_c.length] = 1, q_c.length = q_c.length + 1, pend_c = pend_c || !q_c.signalled, q_c.signalled = true".to_owned()), "{tx:?}");
    assert!(
        tx.contains(&"q_c.length == q_c.capacity | ".to_owned()),
        "{tx:?}"
    );
}

#[test]
fn a_receiver_takes_while_awake_parks_asking_and_wakes_on_pend() {
    let nta = model(FIS);
    let rx = template(&nta, "Rx");
    assert!(rx.to_string().contains("bool awake = false;"), "{rx}");
    let rx = labels(rx);
    for expected in [
        // The head into the binder, the rest shifted down.
        "awake && q_c.length > 0 | v = q_c_val[0], q_c_val[0] = q_c_val[1], q_c_val[1] = q_c_val[2], q_c.length = q_c.length - 1",
        "awake && !(q_c.length > 0) | awake = false, q_c.signalled = false",
        "!awake && (pend_c) | awake = true, pend_c = false",
    ] {
        assert!(rx.contains(&expected.to_owned()), "{expected} in {rx:?}");
    }
}

/// A join parks asking on its first empty ring, in the order the C tests
/// them: a ring that holds a value is not asked on, so the model shows no
/// wake-up the C would not get. The second receive is a take, and nothing
/// parks at its location.
#[test]
fn a_join_parks_asking_on_its_first_empty_ring() {
    let fis = "
        MemoryRegion r(0x1000);
        MemoryRegion s(0x1000);
        ProtectionDomain tx(100);
        ProtectionDomain rx(101);
        Chan c = tx --> rx via r<uint64>;
        Chan d = tx --> rx via s<uint64>;
        System = tx ||| rx;
    ";
    let tx = "
        @bind(microkit.init)
        proc Init() { c!1 -> d!2 -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";
    let rx = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { [c.ready && d.ready] c?v -> d?w -> Notified(); }
    ";
    let rx = labels(template(&model_of(fis, tx, rx), "Rx"));
    let parks: Vec<&String> = rx.iter().filter(|l| l.contains("awake = false")).collect();
    assert_eq!(
        parks,
        ["awake && !(((q_c.length > 0) && (q_d.length > 0)) && (q_c.length > 0)) | awake = false, \
          q_c.signalled = q_c.signalled && !(q_c.length == 0), \
          q_d.signalled = q_d.signalled && !(q_c.length > 0 && q_d.length == 0)"],
        "{rx:?}"
    );
}

/// A guard that is more than `ready`s is outside what fic accepts at the
/// head; the park asks on its own ring and on every ring the guard reads.
#[test]
fn a_receiver_parked_on_another_guard_asks_on_every_ring_it_reads() {
    let fis = "
        MemoryRegion r(0x1000);
        MemoryRegion s(0x1000);
        ProtectionDomain tx(100);
        ProtectionDomain rx(101);
        Chan c = tx --> rx via r<uint64>;
        Chan d = tx --> rx via s<uint64>;
        System = tx ||| rx;
    ";
    let tx = "
        @bind(microkit.init)
        proc Init() { c!1 -> d!2 -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";
    let rx = "
        n: uint64;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { [d.ready && n == 0] c?v -> d?w -> Notified(); }
    ";
    let rx = labels(template(&model_of(fis, tx, rx), "Rx"));
    assert!(
        rx.iter().any(|l| l
            .ends_with("| awake = false, q_c.signalled = false, q_d.signalled = false")
            && l.contains("q_d.length > 0")),
        "{rx:?}"
    );
}

#[test]
fn the_queue_model_loads_in_verifyta() {
    let Some(verifyta) = verifyta() else {
        eprintln!("SKIPPED: verifyta not found");
        return;
    };
    let report = load_in_verifyta(&verifyta, &model(FIS).to_string());
    assert!(accepted(&report), "{report}");
}

/// datadiode's NIC: its IRQ is raised by the Environment; `eth_poll`/
/// `eth_pkt_kind`'s ranged ACSL contracts are chosen on the edge firing
/// `poll`; the opaque `eth_frame()` struct is left unchanged. Reading ACSL
/// needs Frama-C.
#[test]
fn a_ranged_contract_is_chosen_on_the_edge() {
    if std::env::var_os("FRAMAC").is_none() && which::which("frama-c").is_err() {
        eprintln!("SKIPPED: frama-c not found");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/datadiode");
    let out = std::env::temp_dir().join(format!("fic-dd-{}.xta", std::process::id()));
    let status = Command::new(fic_bin())
        .args([
            dir.to_str().unwrap(),
            "--emit=xta",
            "-o",
            out.to_str().unwrap(),
        ])
        .status()
        .expect("runs fic");
    assert!(status.success());
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains("void poll(int fic_r0, int fic_r1) {"),
        "{text}"
    );
    assert!(
        text.contains("select fic_r0 : int[0, 1], fic_r1 : int[0, 3];"),
        "{text}"
    );
    assert!(text.contains("assign poll(fic_r0, fic_r1);"), "{text}");
    // eth_frame's contract fixes the frame's origin; the rest is opaque.
    assert!(
        text.contains(
            "// frame = eth_frame(): opaque, left unchanged but for its contract's fields"
        ),
        "{text}"
    );
    assert!(text.contains("(frame).origin = ORIGIN_OUTER;"), "{text}");
    // The Frame the model keeps: no `data` array; its values travel in o2d.
    assert!(
        text.contains("    int len;\n    int origin;\n} Frame;"),
        "{text}"
    );
    assert!(!text.contains("int data"), "{text}");
    assert!(text.contains("Frame q_o2d_val[3];"), "{text}");
    // The NIC's IRQ as seL4 handles it: the Environment raises it while it
    // is unmasked, masking it; eth_outer takes it, and its ack unmasks it.
    for expected in [
        "bool irq_79_pend;",
        "bool irq_79_masked;",
        "guard !irq_79_masked; assign irq_79_pend = true, irq_79_masked = true;",
        "guard irq_79_pend; assign irq_79_pend = false;",
        "assign irq_79_masked = false;",
        "environment = Environment();",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
}
