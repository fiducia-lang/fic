//! Contract extraction: every called foreign function's contract, lifted
//! into [`FnContract`] by its language's [`Lift`] and collected by function
//! into one [`ContractTable`], each file lifted once. The verifiers (`frama-c
//! -wp`, `pancake2viper`) prove the contracts against the code.
//!
//! Then the call sites are checked against what the model needs: a call
//! whose value is used has a deterministic return value (a unique `ensures
//! retval == E`), and a call in a guard is pure. Pancake contracts only.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Result};

use crate::base::{FfnId, ModuleId};
use crate::tast::{Body, Tast, TyEnv};

use super::calls::{call_sites, Usage};
use super::contract::{ContractTable, FnContract};
use super::{c, pnk, ForeignLang, ForeignModule, ForeignModules};

/// One foreign language's contract lifting.
pub trait Lift {
    /// What a lifting error calls the contract's notation.
    fn notation(&self) -> &'static str;

    /// The contracts of `functions`, called functions of `module` by name,
    /// in the neutral IR, by function. `consts` are the `.fis` constants a
    /// clause may name.
    ///
    /// # Errors
    ///
    /// A clause outside fic's subset, or an identifier that is neither a
    /// parameter nor a constant.
    fn lift(
        &self,
        module: &ForeignModule,
        functions: &[(FfnId, &str)],
        consts: &[&str],
    ) -> Result<HashMap<FfnId, FnContract>>;
}

/// The lifting for `lang`.
fn lifting(lang: ForeignLang) -> &'static dyn Lift {
    match lang {
        ForeignLang::C => &c::C,
        ForeignLang::Pancake => &pnk::Pancake,
    }
}

/// The contract of every foreign function a program calls, each file
/// lifted once, and the call-site checks.
///
/// # Errors
///
/// A contract outside fic's subset, or a call site that fails a check.
pub fn extract(tast: &Tast, foreign: &ForeignModules) -> Result<ContractTable> {
    let Tast { tenv, bodies } = tast;
    let consts: Vec<&str> = tenv.consts.iter().map(|c| c.name.as_str()).collect();
    let mut out = ContractTable::default();
    let mut modules: Vec<ModuleId> = Vec::new();
    for f in foreign.ffis.iter() {
        if !modules.contains(&f.module) {
            modules.push(f.module);
        }
    }
    for id in modules {
        let module = &foreign.modules[id];
        let functions: Vec<(FfnId, &str)> = foreign
            .ffis
            .iter_enumerated()
            .filter(|(_, at)| at.module == id)
            .map(|(f, at)| (f, module.exports[at.index as usize].name.as_str()))
            .collect();
        // Reported in the first program importing the file.
        let file = foreign
            .links
            .iter_enumerated()
            .find(|(_, files)| files.iter().any(|f| f.module == id))
            .map_or_else(String::new, |(pd, _)| tenv.pds[pd].fi.display().to_string());
        let lift = lifting(module.lang());
        let contracts = lift.lift(module, &functions, &consts).map_err(|e| {
            anyhow!(
                "{file}: {} contract error in \"{}\": {e}",
                lift.notation(),
                module.path.display()
            )
        })?;
        for (f, contract) in contracts {
            out.insert(f, contract);
        }
    }
    for (pd, body) in bodies.iter_enumerated() {
        let file = tenv.pds[pd].fi.display().to_string();
        check_calls(tenv, body, &file, &out)?;
    }
    Ok(out)
}

/// A deterministic retval where a call's value is used, purity where the
/// call guards; Pancake contracts only.
fn check_calls(tenv: &TyEnv, body: &Body, file: &str, contracts: &ContractTable) -> Result<()> {
    for site in call_sites(body) {
        let function = site.callee;
        let Some(contract) = contracts.contract(function) else {
            continue;
        };
        if contract.lang != ForeignLang::Pancake {
            continue;
        }
        let name = &tenv.ffis[function].name;
        match site.usage {
            Usage::Statement => {}
            Usage::Value | Usage::Guard => {
                if contract.retval.is_none() {
                    bail!(
                        "{file}: the value of `{name}(…)` is used, but `{name}` has no \
                         deterministic `ensures retval == …` clause; fic cannot extract its \
                         return value for the UPPAAL model (non-deterministic contracts are future work)"
                    );
                }
            }
        }
        if site.usage == Usage::Guard {
            if let Some(why) = &contract.impurity {
                bail!(
                    "{file}: `{name}` is used in a guard but {why}; guard functions must be \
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
    use crate::foreign::contract::Term;
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::frontend::data_layer;
    use crate::parser::parse_foreign;
    use crate::rast::build;
    use crate::rast::env::ast_of;
    use crate::tast::build as build_tast;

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

    /// A project with one program and one Pancake module, `pingpong.pnk`:
    /// its contracts, and the resolved AST naming its functions.
    fn table_for(fi: &str, pnk: &str) -> Result<(ContractTable, TyEnv)> {
        let fiducia = ast_of(
            "const ROUNDS: int = 5;\nProtectionDomain ping(100);\nProtectionDomain pong(101);\n\
             Chan ball = ping <-> pong;\nChan c = pong --> ping;",
            &[("ping", fi)],
        );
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
        foreign.bind(&fiducia);
        let (env, tenv) = data_layer(&fiducia).expect("data layer");
        let (rast, _) = build(&fiducia, env, &mut foreign).expect("builds");
        let (tast, _) = build_tast(rast, tenv).expect("types");
        Ok((extract(&tast, &foreign)?, tast.tenv))
    }

    fn load(fi: &str) -> Result<(ContractTable, TyEnv)> {
        table_for(fi, SOURCE)
    }

    /// `pingpong.pnk`'s function `name`.
    fn named(tenv: &TyEnv, name: &str) -> FfnId {
        let (id, _) = tenv
            .ffis
            .iter_enumerated()
            .find(|(_, f)| f.name == name)
            .expect("called");
        id
    }

    #[test]
    fn no_pancake_imports_means_an_empty_table() {
        let (table, _) = load("rounds: uint;").unwrap();
        assert!(table.is_empty());
    }

    #[test]
    fn contracts_come_from_the_module_and_constants_stay_symbolic() {
        let (table, tenv) = load(
            r#"
import "pingpong.pnk" as io;
rounds: uint;
evt say_ping: io.say_ping();
evt tally:    rounds = io.tally(rounds);
@bind(microkit.init)
proc Init() { ball!0 -> Skip; }
@bind(microkit.notified)
proc Notified() {
    ball?x -> say_ping -> tally -> Skip;
    [io.keep_playing(rounds) != 0] ball!0 -> Notified()
 default Skip;
}
"#,
        )
        .unwrap();
        assert_eq!(table.function_count(), 3, "the called functions only");

        let tally = table.contract(named(&tenv, "tally")).unwrap();
        assert_eq!(
            tally.retval,
            Some(Term::binary("+", Term::Param("r".into()), Term::Int(1)))
        );
        let keep = table.contract(named(&tenv, "keep_playing")).unwrap();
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
            .contract(named(&tenv, "say_ping"))
            .unwrap()
            .retval
            .is_none());
    }

    #[test]
    fn value_uses_need_a_retval_and_guards_need_purity() {
        // poll's range contract has no deterministic retval.
        let err = load(r#"import "pingpong.pnk" as io; x: uint; evt e: x = io.poll();"#)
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
@bind(microkit.notified) proc N() { [io.say_ping() != 0] ball!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("no deterministic"), "{err}");

        // logged has a retval but calls the FFI: rejected in a guard, fine as a value.
        let err = load(
            r#"import "pingpong.pnk" as io; r: uint;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.logged(r) != 0] ball!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("used in a guard but calls the foreign function `@dbg`"),
            "{err}"
        );
        load(r#"import "pingpong.pnk" as io; r: uint; evt e: r = io.logged(r);"#).unwrap();

        // A pure predicate in a guard is accepted.
        load(
            r#"import "pingpong.pnk" as io; r: uint;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.keep_playing(r) != 0] ball!0 -> Skip default Skip; }"#,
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
