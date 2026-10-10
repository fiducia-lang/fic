//! The UPPAAL lowering: each PD's `Orchestration` as one template, read
//! through the public model.

mod common;

use std::collections::HashSet;

use fic::foreign::contract::ContractTable;
use fic::foreign::ForeignModules;
use fic::pass::const_eval::eval;
use fic::pass::symtab::build as build_symtab;
use fic::verify::uppaal::model;
use fic::verify::uppaal::xta::{LocationKind, Nta, Template, Transition};

use common::{accepted, decl_text, load_in_verifyta, single as project, verifyta};

const FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain pd(100);
        ProtectionDomain peer(101);
        Chan ball = pd <-> peer;
        System = pd ||| peer;
    ";

/// The model of a project whose `pd` runs `fi`, without contracts.
fn lowered(fi: &str) -> Nta {
    let fiducia = project(FIS, "pd", fi);
    let foreign = ForeignModules::new();
    let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
    let env = eval(&table).expect("constants fold");
    model(&table, &env, &ContractTable::default()).expect("lowers")
}

/// One template of `nta`, by name.
fn template(nta: Nta, name: &str) -> Template {
    nta.templates
        .into_iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no template {name}"))
}

/// The `pd` template for one program.
fn automaton(fi: &str) -> Template {
    template(lowered(fi), "Pd")
}

fn is_silent(t: &Transition) -> bool {
    t.guard.is_none() && t.sync.is_none() && t.update.is_none()
}

fn edges<'a>(a: &'a Template, source: &str, target: &str) -> Vec<&'a Transition> {
    a.transitions
        .iter()
        .filter(|t| t.source == source && t.target == target)
        .collect()
}

const LOOP: &str = "
        x: int;
        evt a: x = x + 1;
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { a -> Notified(); }
    ";

#[test]
fn init_exit_joins_notified_head() {
    let a = automaton(LOOP);
    assert_eq!(a.init, "pd_init_0");
    let join = edges(&a, "pd_init_1", "pd_notified_0");
    assert_eq!(join.len(), 1);
    assert!(is_silent(join[0]));
}

#[test]
fn notified_exit_loops_to_head() {
    let a = automaton(LOOP);
    let fired = edges(&a, "pd_notified_0", "pd_notified_1");
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].update.as_deref(), Some("a()"));
    let back = edges(&a, "pd_notified_1", "pd_notified_0");
    assert_eq!(back.len(), 1);
    assert!(is_silent(back[0]));
}

#[test]
fn init_locations_are_committed_notified_are_not() {
    let a = automaton(LOOP);
    for l in &a.locations {
        assert_eq!(
            l.kind == LocationKind::Committed,
            l.id.starts_with("pd_init_"),
            "{}",
            l.id
        );
    }
}

#[test]
fn init_and_notified_locations_do_not_collide() {
    let a = automaton(LOOP);
    let ids: HashSet<&str> = a.locations.iter().map(|l| l.id.as_str()).collect();
    let names: HashSet<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(ids.len(), a.locations.len());
    assert_eq!(names.len(), a.locations.len());
    for expected in ["Init", "init_exit", "Notified", "Exit"] {
        assert!(names.contains(expected), "missing {expected}: {names:?}");
    }
}

#[test]
fn div_is_an_unlabelled_self_loop_on_hang() {
    let a = automaton(
        "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Div; }
            ",
    );
    let hang = a
        .locations
        .iter()
        .find(|l| l.name == "hang")
        .expect("a hang location");
    let self_loop = edges(&a, &hang.id, &hang.id);
    assert_eq!(self_loop.len(), 1);
    assert!(is_silent(self_loop[0]));
    let into = a
        .transitions
        .iter()
        .filter(|t| t.target == hang.id && t.source != hang.id)
        .collect::<Vec<_>>();
    assert_eq!(into.len(), 1);
    assert!(is_silent(into[0]));
}

#[test]
fn default_guard_keeps_lean_shape() {
    let a = automaton(
        "
            rounds: int;
            evt tally: rounds = rounds + 1;
            @bind(microkit.init)
            proc Init() { ball!0 -> Skip; }
            @bind(microkit.notified)
            proc Notified() {
                ball?x -> tally -> Skip;
                [rounds < ROUNDS] ball!0 -> Notified()
             default Skip;
            }
            ",
    );
    let to_exit: Vec<_> = a
        .transitions
        .iter()
        .filter(|t| t.target == "pd_notified_1")
        .collect();
    assert_eq!(to_exit.len(), 2, "{to_exit:?}");
    let serve = to_exit
        .iter()
        .find(|t| t.sync.is_some())
        .expect("the guarded send");
    assert_eq!(serve.guard.as_deref(), Some("(rounds) < (ROUNDS)"));
    assert_eq!(serve.sync.as_deref(), Some("ball_c!"));
    let fallthrough = to_exit
        .iter()
        .find(|t| t.sync.is_none())
        .expect("the default");
    assert_eq!(
        fallthrough.guard.as_deref(),
        Some("!((((rounds) < (ROUNDS)) && (true)) || (false))")
    );
    assert!(fallthrough.update.is_none());
}

#[test]
fn guarded_skip_is_a_guarded_silent_edge() {
    let a = automaton(
        "
            x: int;
            evt a: x = 1;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Skip; [x == 1] Skip; }
            ",
    );
    let to_exit = edges(&a, "pd_notified_2", "pd_notified_1");
    assert_eq!(to_exit.len(), 1);
    assert_eq!(to_exit[0].guard.as_deref(), Some("(x) == (1)"));
    assert!(to_exit[0].sync.is_none() && to_exit[0].update.is_none());
}

#[test]
fn repeated_helper_names_are_disambiguated() {
    let a = automaton(
        "
            x: int;
            evt a: x = 1;
            evt b: x = 2;
            evt s: x = 3;
            @bind(microkit.init)
            proc Init() { Skip; }
            @bind(microkit.notified)
            proc Notified() { a -> Step(); b -> Step(); }
            proc Step() { s -> Skip; }
            ",
    );
    let names: Vec<&str> = a.locations.iter().map(|l| l.name.as_str()).collect();
    let unique: HashSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "{names:?}");
    assert!(names.contains(&"Step"), "{names:?}");
    assert_eq!(
        names.iter().filter(|n| n.starts_with("Step_")).count(),
        1,
        "{names:?}"
    );
}

#[test]
fn pd_without_program_keeps_the_stub() {
    let template = template(lowered(LOOP), "Peer");
    assert_eq!(template.locations.len(), 1);
    assert_eq!(template.locations[0].id, "peer_init");
    assert_eq!(template.locations[0].name, "Init");
    assert_eq!(template.locations[0].kind, LocationKind::Normal);
    assert_eq!(template.init, "peer_init");
    assert!(template.transitions.is_empty());
}

const HEX_AND_COMPLEMENT: &str = "
        x: int;
        evt mask: x = (0x10 & ~x) | (x >> 2);
        @bind(microkit.init)
        proc Init() { Skip; }
        @bind(microkit.notified)
        proc Notified() { mask -> Notified(); }
    ";

/// UPPAAL has neither hexadecimal literals nor `~`: a hex literal lowers
/// to its decimal value and `~x` to `-x - 1`.
#[test]
fn hex_and_complement_lower_to_what_uppaal_reads() {
    let fiducia = project(FIS, "pd", HEX_AND_COMPLEMENT);
    let foreign = ForeignModules::new();
    let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
    let env = eval(&table).expect("constants fold");
    let nta = model(&table, &env, &ContractTable::default()).unwrap();
    let pd = nta.templates.iter().find(|t| t.name == "Pd").unwrap();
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
