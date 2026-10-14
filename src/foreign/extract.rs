//! Contract extraction: every imported function's contract, lifted into
//! [`FnContract`] by its language's [`Lift`] and collected by function into
//! one [`ContractTable`], each file lifted once. The verifiers (`frama-c
//! -wp`, `pancake2viper`) prove the contracts against the code.
//!
//! Then the call sites are checked against what the model needs: a call
//! whose value is used has a deterministic return value (a unique `ensures
//! retval == E`), and a call in a guard is pure. Pancake contracts only.

use std::collections::{HashMap, HashSet};

use anyhow::{anyhow, bail, Result};

use super::calls::{call_sites, Usage};
use super::contract::{ContractTable, FnContract};
use super::{c, pnk, ForeignLang, ForeignModule};
use crate::rast::{self, Callee, Decls, ForeignFnRef};
use crate::tast::{ProgramBodies, Tast};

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

/// The lifting for `lang`.
fn lifting(lang: ForeignLang) -> &'static dyn Lift {
    match lang {
        ForeignLang::C => &c::C,
        ForeignLang::Pancake => &pnk::Pancake,
    }
}

/// Every contract a project's imports declare, and the call-site checks.
///
/// # Errors
///
/// A contract outside fic's subset, or a call site that fails a check.
pub fn extract(decls: &Decls, tast: &Tast) -> Result<ContractTable> {
    let consts: Vec<&str> = decls.consts.iter().map(|c| c.name.as_str()).collect();
    let mut out = ContractTable::default();
    let mut lifted = HashSet::new();
    for (program, prog) in tast.programs.iter().zip(decls.programs.iter()) {
        for import in prog.imports.iter() {
            if !lifted.insert(import.module) {
                continue;
            }
            let module = &decls.modules[import.module];
            let lift = lifting(module.lang);
            let contracts = lift.lift(module, &consts).map_err(|e| {
                anyhow!(
                    "{}: {} contract error in \"{}\": {e}",
                    prog.file,
                    lift.notation(),
                    module.path.display()
                )
            })?;
            for (index, f) in (0u32..).zip(&module.ffi) {
                if let Some(contract) = contracts.get(&f.name) {
                    let f = ForeignFnRef {
                        module: import.module,
                        index,
                    };
                    out.insert(f, contract.clone());
                }
            }
        }
        check_calls(decls, prog, program, &out)?;
    }
    Ok(out)
}

/// A deterministic retval where a call's value is used, purity where the
/// call guards; Pancake contracts only.
fn check_calls(
    decls: &Decls,
    prog: &rast::Program,
    program: &ProgramBodies,
    contracts: &ContractTable,
) -> Result<()> {
    let file = &prog.file;
    for site in call_sites(program) {
        let Callee { import, function } = *site.callee;
        let Some(contract) = contracts.contract(function) else {
            continue;
        };
        if contract.lang != ForeignLang::Pancake {
            continue;
        }
        let alias = &prog.imports[import].alias;
        let name = &decls.modules[function.module].ffi[function.index as usize].name;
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
    use crate::rast::build;
    use crate::rast::{Idx, ModuleId};
    use crate::tast::{build as build_tast, Tcx};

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
    fn table_for(fi: &str, pnk: &str) -> Result<(ContractTable, Decls)> {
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
        let (decls, rast, _) = build(&fiducia, foreign).expect("builds");
        let (tcx, _) = Tcx::build(decls).expect("types");
        let (tast, _) = build_tast(&tcx, rast).expect("types");
        Ok((extract(&tcx.decls, &tast)?, tcx.decls))
    }

    fn load(fi: &str) -> Result<(ContractTable, Decls)> {
        table_for(fi, SOURCE)
    }

    /// `pingpong.pnk`'s function `name`.
    fn named(decls: &Decls, name: &str) -> ForeignFnRef {
        let module = ModuleId::new(0);
        let index = decls.modules[module]
            .ffi
            .iter()
            .position(|f| f.name == name);
        ForeignFnRef {
            module,
            index: u32::try_from(index.expect("exported")).unwrap(),
        }
    }

    #[test]
    fn no_pancake_imports_means_an_empty_table() {
        let (table, _) = load("rounds: uint;").unwrap();
        assert!(table.is_empty());
    }

    #[test]
    fn contracts_come_from_the_module_and_constants_stay_symbolic() {
        let (table, decls) = load(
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
        assert_eq!(table.function_count(), 5, "exports only");
        let module = &decls.modules[ModuleId::new(0)];
        assert!(!module.ffi.iter().any(|f| f.name == "hidden"));

        let tally = table.contract(named(&decls, "tally")).unwrap();
        assert_eq!(
            tally.retval,
            Some(Term::binary("+", Term::Param("r".into()), Term::Int(1)))
        );
        let keep = table.contract(named(&decls, "keep_playing")).unwrap();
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
            .contract(named(&decls, "say_ping"))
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
