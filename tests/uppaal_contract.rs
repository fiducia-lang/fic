//! Contracted foreign calls in the UPPAAL model: declared functions, or
//! opaque without a contract.

mod common;

use std::path::{Path, PathBuf};

use fic::foreign::contract::ContractTable;
use fic::foreign::extract;
use fic::foreign::{ForeignLang, ForeignModules};
use fic::parser::parse_foreign;
use fic::pass::const_eval::eval;
use fic::pass::symtab::build as build_symtab;
use fic::verify::uppaal::model;
use fic::verify::uppaal::xta::Template;

use common::{decl_text, single as project};

/// The demo's Pancake module, with its contracts.
const SOURCE: &str = "\
export fun 1 say_ping() { @dbg(0, 0, 0, 1); return 0; }
export fun 1 tally(1 r) {
    /@ requires 0 <= r && r < ROUNDS @/
    /@ ensures retval == r + 1 @/
    return r + 1;
}
export fun 1 keep_playing(1 r) {
    /@ requires 0 <= r @/
    /@ ensures retval == (r < ROUNDS ? 1 : 0) @/
    return r < ROUNDS;
}
";

/// The store holding `pingpong.pnk`, read by the Pancake reader.
fn pancake_module() -> ForeignModules {
    let mut foreign = ForeignModules::new();
    foreign.insert(
        parse_foreign(
            SOURCE,
            Path::new("pingpong.pnk"),
            PathBuf::from("pingpong.pnk"),
            ForeignLang::Pancake,
            &[],
        )
        .unwrap(),
    );
    foreign
}

const PING_FIS: &str = "
        const ROUNDS: int = 5;
        ProtectionDomain ping(100);
        ProtectionDomain pong(101);
        Chan ball = ping <-> pong;
        System = ping ||| pong;
    ";

/// The `Ping` template of a program importing `pingpong.pnk`, lowered
/// with its contracts or with none.
fn ping_template(fi: &str, with_contracts: bool) -> Template {
    let fiducia = project(PING_FIS, "ping", fi);
    let foreign = pancake_module();
    let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
    let env = eval(&table).expect("constants fold");
    let contracts = if with_contracts {
        extract(&table).unwrap()
    } else {
        ContractTable::default()
    };
    let nta = model(&table, &env, &contracts).unwrap();
    nta.templates
        .into_iter()
        .find(|t| t.name == "Ping")
        .unwrap()
}

#[test]
fn pancake_contracts_become_declared_functions() {
    const FI: &str = r#"
import "pingpong.pnk" as io;
rounds: int;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds)] ball!0 -> Notified()
 default Skip;
}
"#;
    let ping = ping_template(FI, true);
    let decls = decl_text(&ping.declarations);
    // The declared function: requires as assert(s), ensures as the return.
    assert!(
            decls.contains("int io_tally(int r) {\n    assert(((0) <= (r)) && ((r) < (ROUNDS)));\n    return (r) + (1);\n}"),
            "{decls}"
        );
    // The event calls it, real arguments, no textual substitution.
    assert!(decls.contains("rounds = io_tally(rounds);"), "{decls}");
    assert!(
        decls.contains("void say_ping() {\n    io_say_ping();\n}"),
        "{decls}"
    );
    let guards: Vec<&str> = ping
        .transitions
        .iter()
        .filter_map(|t| t.guard.as_deref())
        .collect();
    // The predicate's condition guards the send, `!= 0` since the
    // declared function returns a word; the Ccfg's negated default guard
    // (`default Skip`) is its complement, in the Lean shape
    // `!((b₁ && true) || false)`.
    assert!(
        guards.contains(&"(io_keep_playing(rounds)) != (0)"),
        "{guards:?}"
    );
    assert!(
        guards
            .iter()
            .any(|g| g.starts_with("!(") && g.contains("(io_keep_playing(rounds)) != (0)")),
        "{guards:?}"
    );

    // Without contracts the same calls are opaque, as for C imports.
    let ping = ping_template(FI, false);
    assert!(decl_text(&ping.declarations).contains("rounds = /* io.tally() */ 0;"));
}

/// A contracted call whose value is discarded still runs, for its
/// `assert`s, and is not repeated as a comment.
#[test]
fn effect_only_contracted_call_is_still_a_call() {
    let ping = ping_template(
        r#"
import "pingpong.pnk" as io;
evt bump: io.tally(1);
@bind(microkit.init)
proc Init() { Skip; }
@bind(microkit.notified)
proc Notified() { ball?x -> bump -> Skip; }
"#,
        true,
    );
    let decls = decl_text(&ping.declarations);
    // The literal `1` is passed, not a substituted term.
    assert!(
        decls.contains("void bump() {\n    io_tally(1);\n}"),
        "{decls}"
    );
    assert!(!decls.contains("// io.tally"), "{decls}");
}
