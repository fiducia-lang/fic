//! The transpiled model loaded in verifyta, where it is installed.

mod common;

use fic::foreign::contract::ContractTable;
use fic::foreign::ForeignModules;
use fic::pass::const_eval::eval;
use fic::pass::layout::layout;
use fic::pass::resolve::resolve;
use fic::pass::symtab::build as build_symtab;
use fic::rast::build as build_rast;
use fic::xta_backend::model::transpile;

use common::{accepted, decl_text, load_in_verifyta, single as project, verifyta};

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

/// UPPAAL has neither hexadecimal literals nor `~`: a hex literal transpiles
/// to its decimal value and `~x` to `-x - 1`.
#[test]
fn hex_and_complement_transpile_to_what_uppaal_reads() {
    let fiducia = project(FIS, "pd", HEX_AND_COMPLEMENT);
    let foreign = ForeignModules::new();
    let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
    resolve(&table).expect("resolves");
    let layout = layout(&table).expect("lays out");
    let (rast, _) = build_rast(&fiducia, &foreign, &layout).expect("rast builds");
    let env = eval(&table).expect("constants fold");
    let nta = transpile(&rast, &foreign, &env, &ContractTable::default()).unwrap();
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
