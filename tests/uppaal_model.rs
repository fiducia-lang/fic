//! The transpiled model loaded in verifyta, where it is installed.

mod common;

use fic::foreign::contract::ContractTable;
use fic::foreign::ForeignModules;
use fic::pass::const_eval::project as project_consts;
use fic::rast::build as build_rast;
use fic::tast::build as build_tast;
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
    let (rast, _) = build_rast(&fiducia, &foreign).expect("rast builds");
    let (tast, _) = build_tast(&rast, &foreign).expect("tast builds");
    let env = project_consts(&tast);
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
