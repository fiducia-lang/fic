//! The transpiled model loaded in verifyta, where it is installed.

mod common;

use fic::ccfg::build as build_ccfg;
use fic::foreign::contract::ContractTable;
use fic::foreign::ForeignModules;
use fic::rast::{build as build_rast, build_data};
use fic::tast::{build as build_tast, build_data as type_data};
use fic::xta_backend::model::transpile;
use fic::xta_backend::xta::{Nta, Template};

use common::{accepted, decl_text, load_in_verifyta, project, verify_in_verifyta, verifyta};

const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

const HEX_AND_COMPLEMENT: &str = "
        x: int;
        evt mask: x = (0x10 & ~x) | (x >> 2);
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { mask -> Notified(); }
    ";

/// The model of a project: its `.fis` and each PD's program.
fn model(fis: &str, programs: &[(&str, &str)]) -> Nta {
    let rawast = project(fis, programs);
    let (env, _) = build_data(&rawast).expect("data layer resolves");
    let (tenv, _) = type_data(&env).expect("data layer types");
    let (rast, _) = build_rast(&rawast, env, &mut ForeignModules::new()).expect("rast builds");
    let (tast, _) = build_tast(rast, tenv).expect("tast builds");
    let ccfg = build_ccfg(&tast).expect("builds the ccfg");
    transpile(&tast, &ccfg, &ContractTable::default())
}

/// The template named `name`.
fn template<'a>(nta: &'a Nta, name: &str) -> &'a Template {
    nta.templates.iter().find(|t| t.name == name).unwrap()
}

/// The synchronisations on `template`'s transitions.
fn syncs(template: &Template) -> Vec<&str> {
    template
        .transitions
        .iter()
        .filter_map(|t| t.sync.as_deref())
        .collect()
}

/// UPPAAL has neither hexadecimal literals nor `~`: a hex literal transpiles
/// to its decimal value and `~x` to `-x - 1`.
#[test]
fn hex_and_complement_transpile_to_what_uppaal_reads() {
    let nta = model(FIS, &[("pd", HEX_AND_COMPLEMENT)]);
    let pd = template(&nta, "Pd");
    let decls = decl_text(&pd.declarations);
    assert!(
        decls.contains("x = ((16) & ((-(x)) - (1))) | ((x) >> (2));"),
        "{decls}"
    );
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let model = nta.to_string();
    let text = load_in_verifyta(&verifyta, &model);
    assert!(accepted(&text), "verifyta rejected the model:\n{text}");
}

/// Return every ball: receive, then send back.
const RETURN: &str = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { ball? -> ball! -> Notified(); }
    ";

/// A bidirectional channel is two unidirectional ones: each PD sends on the
/// half toward the other and receives from its own.
#[test]
fn a_bidirectional_channel_is_two_unidirectional_ones() {
    let nta = model(FIS, &[("pd", RETURN), ("peer", RETURN)]);
    let text = nta.to_string();
    for half in ["ball_to_pd", "ball_to_peer"] {
        assert!(text.contains(&format!("chan {half}_send;")), "{text}");
        assert!(text.contains(&format!("chan {half}_recv;")), "{text}");
        assert!(text.contains(&format!("bool {half}_rx;")), "{text}");
    }
    assert_eq!(
        syncs(template(&nta, "Pd")),
        ["ball_to_pd_recv?", "ball_to_peer_send!"]
    );
    assert_eq!(
        syncs(template(&nta, "Peer")),
        ["ball_to_peer_recv?", "ball_to_pd_send!"]
    );
}

/// A unidirectional channel is modelled under its own name.
#[test]
fn a_unidirectional_channel_keeps_its_name() {
    let fis = "
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan go = pd --> peer;
        System = pd ||| peer;
    ";
    let send = "
        @bind(microkit.init)
        proc Init() { go! -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";
    let nta = model(
        fis,
        &[
            ("pd", send),
            ("peer", RETURN.replace("ball? -> ball!", "go?").as_str()),
        ],
    );
    assert_eq!(syncs(template(&nta, "Pd")), ["go_send!"]);
    assert_eq!(syncs(template(&nta, "Peer")), ["go_recv?"]);
}

/// A channel named `c`: its relay's two channels stay distinct, `c_send` and
/// `c_recv`, so verifyta loads the model.
#[test]
fn a_channel_named_c_keeps_two_relay_channels() {
    let fis = "
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan c = pd --> peer;
        System = pd ||| peer;
    ";
    let send = "
        @bind(microkit.init)
        proc Init() { c! -> Skip; }
        @bind(microkit.notified)
        proc Notified() { Skip; }
    ";
    let nta = model(
        fis,
        &[
            ("pd", send),
            ("peer", RETURN.replace("ball? -> ball!", "c?").as_str()),
        ],
    );
    let text = nta.to_string();
    assert!(
        text.contains("chan c_send;") && text.contains("chan c_recv;"),
        "{text}"
    );
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let report = load_in_verifyta(&verifyta, &text);
    assert!(accepted(&report), "verifyta rejected the model:\n{report}");
}

/// Two structs, the outer one declared first, and a PD reading a field of
/// its struct local in a guard and an event.
const STRUCTS: &str = "
        struct Slot { flags: uint16; msg: Message; }
        struct Message { length: uint16; ok: bool; data: byte[3]; }
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

const READS_A_FIELD: &str = "
        slot: Slot;
        n: uint16;
        evt measure: n = slot.msg.length;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() {
            ball? -> ([slot.msg.length == 0 && !(slot.msg.ok)] measure -> Notified()
                   [] [slot.msg.length != 0 || slot.msg.ok] ball! -> Notified());
        }
    ";

/// A struct is a UPPAAL struct of its fields but its arrays, declared
/// after the structs its fields are of; a struct local's default
/// initialises every field.
#[test]
fn a_struct_is_a_uppaal_struct_of_the_same_fields() {
    let nta = model(STRUCTS, &[("pd", READS_A_FIELD), ("peer", RETURN)]);
    let text = nta.to_string();
    let message = text.find("} Message;").expect("Message typedef");
    let slot = text.find("} Slot;").expect("Slot typedef");
    assert!(message < slot, "{text}");
    assert!(
        text.contains("typedef struct {\n    int length;\n    bool ok;\n} Message;"),
        "{text}"
    );
    let decls = decl_text(&template(&nta, "Pd").declarations);
    assert!(
        decls.contains("Slot slot = { 0, { 0, false } };"),
        "{decls}"
    );
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let report = load_in_verifyta(&verifyta, &text);
    assert!(accepted(&report), "verifyta rejected the model:\n{report}");
}

/// A struct named like a UTAP keyword gets `_t`; a PD named like a struct
/// gets its own template name, its instance unchanged.
#[test]
fn a_struct_or_template_name_clash_is_renamed() {
    let fis = "
        struct system { n: int32; }
        struct Pd { n: int32; }
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";
    let nta = model(fis, &[("pd", RETURN), ("peer", RETURN)]);
    let text = nta.to_string();
    assert!(text.contains("} system_t;"), "{text}");
    assert!(text.contains("} Pd;"), "{text}");
    assert!(nta.templates.iter().any(|t| t.name == "PdPd"), "{text}");
    assert!(text.contains("pd = PdPd();"), "{text}");
}

/// `client` calls `server` with a value on `n`; `server` waits on `one`
/// then `two`, so it can take the call at either resume point.
const CALL: &str = "
        ProtectionDomain client(100);
        ProtectionDomain server(200);
        Chan one = client --> server;
        Chan two = client --> server;
        Sync Chan<int32> n = client --> server;
        System = client ||| server;
    ";

const CALLER: &str = "
        x: int32;
        evt inc: x = x + 7;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { [x == 0] inc -> n!x -> one! -> two! -> Skip default Skip; }
    ";

const CALLEE: &str = "
        got: int32;
        evt take.|v: int32|: got = v;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { one? -> two? -> Notified(); }
        @bind(microkit.protected)
        proc Serve() { n?y -> take.y -> Serve(); }
    ";

/// An event's carriers are its function's parameters, passed at each use.
#[test]
fn an_event_carrier_is_a_parameter_of_its_function() {
    let nta = model(CALL, &[("client", CALLER), ("server", CALLEE)]);
    let text = nta.to_string();
    assert!(
        text.contains("void take(int v) {\n    got = v;\n}"),
        "{text}"
    );
    assert!(text.contains("assign take(y);"), "{text}");
}

/// A call enters `protected` from a resume point (the head, or a location
/// that can park), the value in `n_val`; the caller waits until
/// `protected`'s head answers on `ret_server` and goes back to where the
/// call came from.
#[test]
fn a_sync_call_enters_protected_at_each_resume_point() {
    let nta = model(CALL, &[("client", CALLER), ("server", CALLEE)]);
    let text = nta.to_string();
    assert!(text.contains("int n_val;"), "{text}");
    let client = template(&nta, "Client");
    let call = client
        .transitions
        .iter()
        .find(|t| t.sync.as_deref() == Some("n!"))
        .expect("the call");
    assert_eq!(call.update.as_deref(), Some("n_val = x"), "{text}");
    assert!(
        client
            .transitions
            .iter()
            .any(|t| t.source == call.target && t.sync.as_deref() == Some("ret_server?")),
        "{text}"
    );
    let server = template(&nta, "Server");
    let calls: Vec<_> = server
        .transitions
        .iter()
        .filter(|t| t.sync.as_deref() == Some("n?"))
        .collect();
    assert_eq!(calls.len(), 2, "{text}");
    for (k, t) in calls.iter().enumerate() {
        assert_eq!(
            t.update.as_deref(),
            Some(format!("y = n_val, prot_from = {k}").as_str()),
            "{text}"
        );
    }
    let back: Vec<_> = server
        .transitions
        .iter()
        .filter(|t| {
            t.guard
                .as_deref()
                .is_some_and(|g| g.starts_with("prot_from == "))
        })
        .collect();
    assert_eq!(back.len(), 2, "{text}");
    for (call, ret) in calls.iter().zip(&back) {
        assert_eq!(call.source, ret.target, "{text}");
        assert_eq!(ret.sync.as_deref(), Some("ret_server!"), "{text}");
    }
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let report = verify_in_verifyta(&verifyta, &text, "A[] not deadlock\nE<> server.got == 7\n");
    assert_eq!(
        report.matches("Formula is satisfied").count(),
        2,
        "{report}"
    );
}

/// A callee that binds no `protected` answers each call at once, as
/// libmicrokit's default `protected()` does: the caller does not wait forever.
#[test]
fn a_callee_without_protected_answers_at_once() {
    let callee = "
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { one? -> two? -> Notified(); }
    ";
    let nta = model(CALL, &[("client", CALLER), ("server", callee)]);
    let text = nta.to_string();
    let server = template(&nta, "Server");
    let answers = server
        .transitions
        .iter()
        .filter(|t| t.sync.as_deref() == Some("ret_server!"))
        .count();
    assert_eq!(answers, 2, "{text}");
    let Some(verifyta) = verifyta() else {
        eprintln!("skipping: verifyta not found ($VERIFYTA or PATH)");
        return;
    };
    let report = verify_in_verifyta(&verifyta, &text, "A[] not deadlock\nE<> client.x == 7\n");
    assert_eq!(
        report.matches("Formula is satisfied").count(),
        2,
        "{report}"
    );
}
