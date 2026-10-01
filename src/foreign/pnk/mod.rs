//! Pancake leaves: contracts for the UPPAAL model.
//!
//! A `.pnk` import's Viper contracts (`/@ requires … @/`, `/@ ensures … @/`)
//! come in with its signatures, read by this module's own `pnk` into the
//! symbol table's foreign modules, and are turned here into the UPPAAL
//! model's contract for each call. `pancake2viper` proves the contracts
//! against the code; UPPAAL assumes them (see `demo/pingpongpan/README.md`).
//!
//! ```text
//! <pd>.fi imports a.pnk ─► ForeignModule (annotations) ─► contract::FnContract
//!                                                                  │
//!                                                      ContractTable (per PD, per alias)
//!                                                                  │
//!                                            uppaal::lower declares contracts as functions
//! ```
//!
//! Contract extraction is easy for Pancake specifically: an exported
//! function takes and returns only words and can't see the generated C's
//! state, so its whole effect on the model is its return value — exactly
//! the `ensures` on `retval`. This is extraction, not summarisation: fic
//! trusts and mechanically translates the contract as written, deriving
//! nothing by its own analysis — "summary" is reserved for a future,
//! genuinely inferential approach (#149).

pub mod calls;
pub mod contract;
// Named for the language, like `c.rs`/`rust.rs` in `foreign/` — coincides
// with this directory's own name, not an accidental duplication.
#[allow(clippy::module_inception)]
mod pnk;

pub(crate) use pnk::read;

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::{anyhow, bail, Result};

use crate::ast::{Fiducia, Import, Program, System};
use crate::eval::fold::ConstValue;
use crate::pass::const_eval::ConstEnv;
use crate::symtab::SymbolTable;
use calls::{collect_calls, Usage};
use contract::FnContract;

/// Contracts of every Pancake function callable from a project, keyed by
/// protection domain and import alias. Empty when no PD imports `.pnk`.
#[derive(Debug, Default)]
pub struct ContractTable {
    pds: HashMap<String, PdContracts>,
}

/// One PD's Pancake imports: alias → function name → contract.
#[derive(Debug, Default)]
struct PdContracts {
    aliases: HashMap<String, HashMap<String, FnContract>>,
}

impl ContractTable {
    /// Build the table from the symbol table's foreign modules and check
    /// every Pancake call site of every program: a call whose value is used
    /// has a deterministic retval, and a call in a guard is pure (the
    /// generated C may evaluate a guard more than once, and a UPPAAL guard
    /// must be side-effect free). That a callee exists and is exported is
    /// `resolve`'s check; its arity is the typing context's.
    ///
    /// # Errors
    ///
    /// A contract outside fic's subset, or a call site that fails a check.
    pub fn build(table: &SymbolTable<'_>) -> Result<ContractTable> {
        let consts: Vec<&str> = table
            .system()
            .consts
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        let mut out = ContractTable::default();
        for (pd, scope) in table.programs() {
            let program = scope.program().ast();
            let imports = pancake_imports(program);
            if imports.is_empty() {
                continue;
            }
            let mut aliases: HashMap<String, HashMap<String, FnContract>> = HashMap::new();
            for (alias, _) in imports {
                let functions = aliases.entry(alias.to_owned()).or_default();
                // A file that could not be read was reported by the driver.
                let Some(foreign) = scope.foreign_scope(alias) else {
                    continue;
                };
                let module = foreign.module();
                for f in &module.fns {
                    let contract = FnContract::from_foreign(f, &consts).map_err(|e| {
                        anyhow!(
                            "{}: Pancake contract error in \"{}\": {e}",
                            program.filename,
                            module.path.display()
                        )
                    })?;
                    functions.entry(f.name.clone()).or_insert(contract);
                }
            }
            check_calls(program, &aliases)?;
            out.pds.insert(pd.to_owned(), PdContracts { aliases });
        }
        Ok(out)
    }

    /// `true` when `alias` names a Pancake import of `pd`.
    pub fn is_pancake_alias(&self, pd: &str, alias: &str) -> bool {
        self.pds
            .get(pd)
            .is_some_and(|p| p.aliases.contains_key(alias))
    }

    /// The contract of `alias.fn_name` in `pd`, if it is a Pancake call.
    pub fn contract(&self, pd: &str, alias: &str, fn_name: &str) -> Option<&FnContract> {
        self.pds.get(pd)?.aliases.get(alias)?.get(fn_name)
    }

    /// `true` when no PD has Pancake contracts.
    pub fn is_empty(&self) -> bool {
        self.pds.is_empty()
    }

    /// Number of Pancake functions across all PDs and aliases.
    pub fn function_count(&self) -> usize {
        self.pds
            .values()
            .flat_map(|p| p.aliases.values())
            .map(HashMap::len)
            .sum()
    }

    /// Every `(alias, contract)` pair `pd` imports, sorted by `(alias,
    /// contract.name)` — deterministic, so the declared UPPAAL function per
    /// pair comes out in the same order on every run.
    pub fn functions(&self, pd: &str) -> Vec<(&str, &FnContract)> {
        let Some(p) = self.pds.get(pd) else {
            return Vec::new();
        };
        let mut out: Vec<(&str, &FnContract)> = p
            .aliases
            .iter()
            .flat_map(|(alias, fns)| fns.values().map(move |c| (alias.as_str(), c)))
            .collect();
        out.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        out
    }
}

/// The `.pnk` imports of a program, in import order: `(alias, path)`.
pub fn pancake_imports(program: &Program) -> Vec<(&str, &std::path::Path)> {
    program
        .imports
        .iter()
        .filter_map(|i| match i {
            Import::PancakeFile { path, alias, .. } => Some((alias.as_str(), path.as_path())),
            _ => None,
        })
        .collect()
}

/// `true` when some PD imports a `.pnk` file.
pub fn has_pancake_imports(fiducia: &Fiducia) -> bool {
    fiducia
        .programs
        .iter()
        .any(|p| !pancake_imports(&p.program).is_empty())
}

/// The Microkit calls `filib` provides to Pancake. `@name(0, 0, 0, x)` calls the
/// C symbol `ffi<name>`, which is also the verifier method pancake2viper
/// expects. Channel operations are absent on purpose: an event performed from
/// Pancake is invisible to the model.
pub const MICROKIT_FFI: [&str; 3] = [
    "microkit_dbg_putc",
    "microkit_dbg_put8",
    "microkit_dbg_put32",
];

/// `filib`'s Pancake wrappers over [`MICROKIT_FFI`], one function per FFI under
/// its C name, so a program writes `microkit_dbg_putc(ch);` and never `CakeML`'s
/// four-argument FFI shape. Part of [`types_pnk`]'s header.
pub const MICROKIT_PNK: &str = include_str!("../../../filib/pnk/microkit.pnk");

/// File name of the Pancake data-layer header: `<project>_types.pnk`.
pub fn types_pnk_name(stem: &str) -> String {
    format!("{stem}_types.pnk")
}

/// The header a `.pnk` includes as `"<project>_types.pnk"`: one `#define` per
/// folded constant, under the name the `.fis` declares and a contract prints;
/// then a verifier declaration for each of [`MICROKIT_FFI`] and the wrappers
/// over them ([`MICROKIT_PNK`]), so a program calling one declares nothing
/// itself. Structs are not translated.
pub fn types_pnk(system: &System, env: &ConstEnv, stem: &str) -> String {
    let guard = format!("FIC_{}_TYPES_PNK", stem.to_ascii_uppercase());
    let mut out = String::new();
    out.push_str("/* Generated by fic — the system data layer for Pancake. Do not edit. */\n");
    let _ = writeln!(out, "#ifndef {guard}\n#define {guard}\n");
    for c in &system.consts {
        match env.const_values.get(&c.name) {
            Some(ConstValue::Int(v)) => {
                let _ = writeln!(out, "#define {} {v}", c.name);
            }
            Some(ConstValue::Bool(b)) => {
                let _ = writeln!(out, "#define {} {b}", c.name);
            }
            None => {}
        }
    }
    out.push_str("\n/* The Microkit FFIs fic provides. */\n");
    for name in MICROKIT_FFI {
        let _ = writeln!(
            out,
            "/@ method ffi{name}(c: Int, cl: Int, a: Int, al: Int) @/"
        );
    }
    out.push('\n');
    out.push_str(MICROKIT_PNK);
    let _ = writeln!(out, "\n#endif /* {guard} */");
    out
}

/// The call-site checks a contract needs: a deterministic retval where the
/// value is used, purity where the call guards.
fn check_calls(
    program: &Program,
    aliases: &HashMap<String, HashMap<String, FnContract>>,
) -> Result<()> {
    let file = &program.filename;
    for site in collect_calls(program) {
        let alias = &site.call.alias;
        let name = &site.call.fn_name;
        let Some(functions) = aliases.get(alias) else {
            continue;
        };
        // An unknown export is `resolve`'s diagnostic.
        let Some(contract) = functions.get(name) else {
            continue;
        };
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
    use crate::foreign::{ForeignLang, ForeignModules};
    use crate::parser::{parse_foreign, parse_program, parse_system};
    use crate::pass::symtab::build as build_symtab;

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
        let system = parse_system("const ROUNDS: int = 5;\nProtectionDomain ping(100);").unwrap();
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
            )
            .unwrap(),
        );
        let table = build_symtab(&fiducia, &foreign).unwrap();
        ContractTable::build(&table)
    }

    fn load(fi: &str) -> Result<ContractTable> {
        table_for(fi, SOURCE)
    }

    #[test]
    fn types_header_declares_the_microkit_ffis() {
        let system =
            parse_system("const ROUNDS: int = 5;\nProtectionDomain p(1);").expect("system parses");
        let mut fiducia = Fiducia {
            system,
            programs: Vec::new(),
        };
        fiducia.system.filename = "pp.fis".into();
        let foreign = ForeignModules::new();
        let table = build_symtab(&fiducia, &foreign).expect("symtab builds");
        let env = crate::pass::const_eval::eval(&table).expect("constants fold");

        let header = types_pnk(&fiducia.system, &env, "pp");
        assert!(header.contains("#define ROUNDS 5"), "{header}");
        for name in ["putc", "put8", "put32"] {
            assert!(
                header.contains(&format!(
                    "/@ method ffimicrokit_dbg_{name}(c: Int, cl: Int, a: Int, al: Int) @/"
                )),
                "{header}"
            );
        }
        // Inside the guard, so a second include declares nothing twice.
        let endif = header.find("#endif").unwrap();
        assert!(header.find("ffimicrokit_dbg_put32").unwrap() < endif);
        assert!(header.find("fun 1 microkit_dbg_put32(").unwrap() < endif);
    }

    /// One wrapper per declared FFI, under its name, calling it.
    #[test]
    fn filib_wraps_every_microkit_ffi() {
        for name in MICROKIT_FFI {
            assert!(
                MICROKIT_PNK.contains(&format!("fun 1 {name}(")),
                "filib wraps no `{name}`"
            );
            assert!(
                MICROKIT_PNK.contains(&format!("@{name}(0, 0, 0, ")),
                "filib's `{name}` does not call its FFI"
            );
        }
        assert_eq!(MICROKIT_PNK.matches("fun 1 ").count(), MICROKIT_FFI.len());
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
        assert!(table.is_pancake_alias("ping", "io"));
        assert!(!table.is_pancake_alias("ping", "eth"));
        assert!(!table.is_pancake_alias("pong", "io"));
        assert_eq!(table.function_count(), 5, "exports only");
        assert!(table.contract("ping", "io", "hidden").is_none());
        assert!(table.contract("ping", "eth", "tally").is_none());

        let tally = table.contract("ping", "io", "tally").unwrap();
        assert_eq!(tally.retval.as_ref().unwrap().to_uppaal(), "(r) + (1)");
        let keep = table.contract("ping", "io", "keep_playing").unwrap();
        assert_eq!(
            keep.retval.as_ref().unwrap().to_uppaal(),
            "((r) < (ROUNDS)) ? (1) : (0)"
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
