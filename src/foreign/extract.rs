//! Contract extraction: every imported function's contract, lifted from its
//! own notation into the neutral IR ([`FnContract`]) by its language's
//! [`Lift`], collected per protection domain and import alias into one
//! [`ContractTable`]. Each file is lifted once, however many programs import
//! it. Contract *extraction*, never summarisation: fic trusts
//! the contract as written and translates it mechanically; the verifiers
//! (`frama-c -wp`, `pancake2viper`) prove it against the code.
//!
//! Then each program's call sites are checked against what the model needs:
//! a call whose value is used must have a deterministic return value (a
//! unique `ensures retval == E`), and a call in a guard must be pure. Only
//! Pancake contracts are checked today.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, bail, Result};

use super::calls::{call_sites, Usage};
use super::contract::{ContractTable, FnContract, PdContracts};
use super::{c, pnk, ForeignLang, ForeignModule, ForeignModules};
use crate::rast::{Callee, Program, Rast};

/// One foreign language's contract lifting.
pub trait Lift {
    /// What a lifting error calls the contract's notation.
    fn notation(&self) -> &'static str;

    /// Every contract of `module` in the neutral IR, by function name.
    /// `consts` are the `.fis` constants a clause may name.
    ///
    /// # Errors
    ///
    /// A clause outside fic's subset, or an identifier that is neither a
    /// parameter nor a constant.
    fn lift(&self, module: &ForeignModule, consts: &[&str]) -> Result<HashMap<String, FnContract>>;
}

/// The lifting for `lang`; `None` for a language with no contracts.
fn lifting(lang: ForeignLang) -> Option<&'static dyn Lift> {
    match lang {
        ForeignLang::C => Some(&c::C),
        ForeignLang::Pancake => Some(&pnk::Pancake),
        ForeignLang::Rust => None,
    }
}

/// Every contract a project's imports declare, and the call-site checks.
///
/// # Errors
///
/// A contract outside fic's subset, or a call site that fails a check.
pub fn extract(rast: &Rast, foreign: &ForeignModules) -> Result<ContractTable> {
    let consts: Vec<&str> = rast.consts.iter().map(|c| c.name.as_str()).collect();
    let mut out = ContractTable::default();
    let mut lifted: HashMap<&Path, HashMap<String, FnContract>> = HashMap::new();
    for program in rast.programs.iter() {
        let mut pd_contracts = PdContracts::default();
        let mut any = false;
        for import in program.imports.iter() {
            let Some(lift) = lifting(import.lang) else {
                continue;
            };
            // A file that could not be read was reported by `load`.
            let Some(module) = foreign.get(&rast.modules[import.module]) else {
                continue;
            };
            if !lifted.contains_key(module.path.as_path()) {
                let contracts = lift.lift(module, &consts).map_err(|e| {
                    anyhow!(
                        "{}: {} contract error in \"{}\": {e}",
                        program.file,
                        lift.notation(),
                        module.path.display()
                    )
                })?;
                lifted.insert(module.path.as_path(), contracts);
            }
            let functions = lifted[module.path.as_path()].clone();
            if !functions.is_empty() {
                any = true;
                pd_contracts.insert_alias(import.alias.clone(), functions);
            }
        }
        check_calls(rast, program, foreign, &pd_contracts)?;
        if any {
            out.insert_pd(rast.pds[program.pd].name.clone(), pd_contracts);
        }
    }
    Ok(out)
}

/// A deterministic retval where a call's value is used, purity where the
/// call guards; Pancake contracts only.
fn check_calls(
    rast: &Rast,
    program: &Program,
    foreign: &ForeignModules,
    contracts: &PdContracts,
) -> Result<()> {
    let file = &program.file;
    for site in call_sites(program) {
        // A function of an unread file has no contract.
        let Callee::Foreign { import, function } = site.callee else {
            continue;
        };
        let alias = &program.imports[*import].alias;
        let Some(module) = foreign.get(&rast.modules[function.module]) else {
            continue;
        };
        let name = &module.ffi[function.index as usize].name;
        let Some(contract) = contracts.contract(alias, name) else {
            continue;
        };
        if contract.lang != ForeignLang::Pancake {
            continue;
        }
        match site.usage {
            Usage::Statement => {}
            Usage::Value | Usage::Guard => {
                if contract.retval.is_none() {
                    bail!(
                        "{file}: the value of `{alias}.{name}(…)` is used, but `{name}` has no \
                         deterministic `ensures retval == …` clause; fic cannot extract its \
                         return value for the UPPAAL model (non-deterministic contracts are future work)"
                    );
                }
            }
        }
        if site.usage == Usage::Guard {
            if let Some(why) = &contract.impurity {
                bail!(
                    "{file}: `{alias}.{name}` is used in a guard but {why}; guard functions must be \
                     side-effect free (the generated C may evaluate a guard more than once)"
                );
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::ast::{Fiducia, PdProgram};
    use crate::foreign::contract::Term;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::{layout::layout, resolve::resolve, symtab::build as build_symtab};
    use crate::rast::build;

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
export fun 1 poll() {
    /@ ensures 0 <= retval && retval <= 1 @/
    return 0;
}
export fun 1 logged(1 r) {
    /@ ensures retval == r @/
    @dbg(0, 0, 0, r);
    return r;
}
fun 1 hidden(1 r) { return r; }
";

    /// A project with one program and one Pancake module, `pingpong.pnk`.
    fn table_for(fi: &str, pnk: &str) -> Result<ContractTable> {
        let system = parse_system(
            "const ROUNDS: int = 5;\nProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;\nChan c = pong --> ping;",
        )
        .unwrap();
        let mut program = parse_program(fi).unwrap();
        program.filename = "ping.fi".to_owned();
        program.resolve_imports_as_written();
        let fiducia = Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_owned(),
                program,
            }],
        };
        let mut foreign = ForeignModules::new();
        foreign.insert(
            parse_foreign(
                pnk,
                Path::new("pingpong.pnk"),
                PathBuf::from("pingpong.pnk"),
                ForeignLang::Pancake,
                &[],
            )
            .unwrap(),
        );
        let table = build_symtab(&fiducia, &foreign).unwrap();
        resolve(&table).expect("resolves");
        let layout = layout(&table).expect("lays out");
        let (rast, _) = build(&fiducia, &foreign, &layout).expect("builds");
        extract(&rast, &foreign)
    }

    fn load(fi: &str) -> Result<ContractTable> {
        table_for(fi, SOURCE)
    }

    #[test]
    fn no_pancake_imports_means_an_empty_table() {
        let table = load(r#"import "pingpong.h" as io;"#).unwrap();
        assert!(table.is_empty());
    }

    #[test]
    fn contracts_come_from_the_module_and_constants_stay_symbolic() {
        let table = load(
            r#"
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
"#,
        )
        .unwrap();
        assert!(table.is_contracted_alias("ping", "io"));
        assert!(!table.is_contracted_alias("ping", "eth"));
        assert!(!table.is_contracted_alias("pong", "io"));
        assert_eq!(table.function_count(), 5, "exports only");
        assert!(table.contract("ping", "io", "hidden").is_none());
        assert!(table.contract("ping", "eth", "tally").is_none());

        let tally = table.contract("ping", "io", "tally").unwrap();
        assert_eq!(
            tally.retval,
            Some(Term::binary("+", Term::Param("r".into()), Term::Int(1)))
        );
        let keep = table.contract("ping", "io", "keep_playing").unwrap();
        assert_eq!(
            keep.retval,
            Some(Term::Ternary {
                cond: Box::new(Term::binary(
                    "<",
                    Term::Param("r".into()),
                    Term::Param("ROUNDS".into())
                )),
                then: Box::new(Term::Int(1)),
                els: Box::new(Term::Int(0)),
            })
        );
        assert!(table
            .contract("ping", "io", "say_ping")
            .unwrap()
            .retval
            .is_none());
    }

    #[test]
    fn value_uses_need_a_retval_and_guards_need_purity() {
        // poll's range contract has no deterministic retval.
        let err = load(r#"import "pingpong.pnk" as io; x: int; evt e: x = io.poll();"#)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("no deterministic `ensures retval == …`"),
            "{err}"
        );
        // …but calling it for effect is fine.
        load(r#"import "pingpong.pnk" as io; evt e: io.poll();"#).unwrap();

        // say_ping has no retval: rejected in a guard.
        let err = load(
            r#"import "pingpong.pnk" as io;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.say_ping()] c!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("no deterministic"), "{err}");

        // logged has a retval but calls the FFI: rejected in a guard, fine as a value.
        let err = load(
            r#"import "pingpong.pnk" as io; r: int;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.logged(r)] c!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("used in a guard but calls the foreign function `@dbg`"),
            "{err}"
        );
        load(r#"import "pingpong.pnk" as io; r: int; evt e: r = io.logged(r);"#).unwrap();

        // A pure predicate in a guard is accepted.
        load(
            r#"import "pingpong.pnk" as io; r: int;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.keep_playing(r)] c!0 -> Skip default Skip; }"#,
        )
        .unwrap();
    }

    #[test]
    fn a_clause_outside_the_subset_names_the_file() {
        let err = table_for(
            r#"import "pingpong.pnk" as io; evt e: io.f();"#,
            "export fun 1 f() {\n    /@ ensures forall i: Int :: i >= 0 @/\n    return 0;\n}\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("ping.fi: Pancake contract error in \"pingpong.pnk\""),
            "{err}"
        );
        assert!(err.contains("quantifier `forall`"), "{err}");
    }

    #[test]
    fn a_clause_may_name_a_system_constant_but_nothing_else() {
        let err = table_for(
            r#"import "pingpong.pnk" as io; evt e: io.f();"#,
            "export fun 1 f() {\n    /@ ensures retval == LIMIT @/\n    return 0;\n}\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("`LIMIT`, which is neither a parameter nor a `.fis` constant"),
            "{err}"
        );
        table_for(
            r#"import "pingpong.pnk" as io; evt e: io.f();"#,
            "export fun 1 f() {\n    /@ ensures retval == ROUNDS @/\n    return 0;\n}\n",
        )
        .unwrap();
    }
}
