//! Pancake leaves: contracts as summaries for the UPPAAL model.
//!
//! A `.pnk` import brings a Pancake program into a protection domain. Its
//! `export fun`s are compiled by the verified `CakeML`/Pancake compiler and
//! called from the generated C; their Viper contracts (`/@ requires … @/`,
//! `/@ ensures … @/`) are read here — through the compiler's own explorer
//! listing, never a second Pancake parser — and turned into the UPPAAL
//! model's summary of each call. pancake2viper proves the contracts against
//! the code; UPPAAL assumes them (see `demo/pingpongpan/README.md`).
//!
//! ```text
//! <pd>.fi imports a.pnk, b.pnk ─┐
//!                               ▼  concatenate, cpp -P (+ <project>_types.pnk)
//!                     build/gen/<pd>_pancake.pnk
//!                               │  cake --pancake --explore
//!                               ▼
//!                     explorer listing ─► explore::decode ─► contract::FnContract
//!                                                                 │
//!                                                     ContractTable (per PD)
//!                                                                 │
//!                                          uppaal::lower substitutes summaries
//! ```
//!
//! The per-PD program is one Pancake program (all of the PD's `.pnk` imports
//! concatenated in import order — the sDDF `cat … | cpp -P` convention), so
//! every alias of a PD resolves against the same function table; the alias
//! is a Fiducia-level prefix only.
//!
//! This is the Pancake instance of the function-summarisation stage (#149):
//! because an exported Pancake function receives words and returns one word,
//! and cannot see the generated C's state, its whole effect on the model is
//! its return value — the summary is exactly the `ensures` on `retval`.

pub mod calls;
pub mod contract;
pub mod explore;
pub mod sexpr;
pub mod toolchain;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};

use crate::ast::{Fiducia, Import, PdProgram, Program, System};
use crate::emit::c::{header_guard, system_header_stem};
use crate::eval::fold::ConstValue;
use crate::pass::data::DataEnv;
use calls::{collect_calls, Usage};
use contract::FnContract;
use explore::{exported_functions, PancakeProgram};

/// Symbols an exported Pancake function must not be named after: they clash
/// with the generated unit's own definitions or the Pancake runtime.
const RESERVED_NAMES: &[&str] = &["init", "notified", "protected", "main"];
const RESERVED_PREFIXES: &[&str] = &["cml_", "fic_"];

/// Contracts of every Pancake function callable from a project, keyed by
/// protection domain. Empty when no PD imports `.pnk`.
#[derive(Debug, Default)]
pub struct ContractTable {
    pds: HashMap<String, PdContracts>,
}

/// One PD's Pancake program: its import aliases and function contracts.
#[derive(Debug, Default)]
struct PdContracts {
    aliases: HashSet<String>,
    functions: HashMap<String, FnContract>,
}

impl ContractTable {
    /// `true` when `alias` names a Pancake import of `pd`.
    pub fn is_pancake_alias(&self, pd: &str, alias: &str) -> bool {
        self.pds.get(pd).is_some_and(|p| p.aliases.contains(alias))
    }

    /// The contract of `alias.fn_name` in `pd`, if it is a Pancake call.
    pub fn contract(&self, pd: &str, alias: &str, fn_name: &str) -> Option<&FnContract> {
        let p = self.pds.get(pd)?;
        if !p.aliases.contains(alias) {
            return None;
        }
        p.functions.get(fn_name)
    }

    /// `true` when no PD has Pancake contracts.
    pub fn is_empty(&self) -> bool {
        self.pds.is_empty()
    }

    /// Number of Pancake functions across all PDs.
    pub fn function_count(&self) -> usize {
        self.pds.values().map(|p| p.functions.len()).sum()
    }

    /// Every shared-memory ghost field any contract mentions, sorted. The
    /// model declares one global per field: shared memory is exactly what
    /// every template can see.
    pub fn ghost_fields(&self) -> BTreeSet<String> {
        self.pds
            .values()
            .flat_map(|p| p.functions.values())
            .flat_map(|c| c.ghost_fields().into_iter().map(str::to_string))
            .collect()
    }
}

/// The `.pnk` imports of a program, in import order: `(alias, path)`.
pub fn pancake_imports(program: &Program) -> Vec<(&str, &Path)> {
    program
        .imports
        .iter()
        .filter_map(|i| match i {
            Import::PancakeFile { path, alias } => Some((alias.as_str(), path.as_path())),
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

/// File name of the Pancake data-layer header: `<project>_types.pnk`.
pub fn types_pnk_name(system: &System) -> String {
    format!("{}_types.pnk", system_header_stem(system))
}

/// The data layer for Pancake: one `#define` per folded constant, so a
/// `.pnk` can `#include "<project>_types.pnk"` and use the same names the
/// `.fis` declares. Structs are not translated (Pancake has no named struct
/// layout fic could mirror yet).
pub fn types_pnk(system: &System, env: &DataEnv) -> String {
    let stem = system_header_stem(system);
    let guard = format!("{}_PNK", header_guard(&stem).trim_end_matches("_H"));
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
    let _ = writeln!(out, "\n#endif /* {guard} */");
    out
}

/// Load the contracts of every Pancake import in the project by
/// preprocessing each PD's `.pnk` files and running `cake --pancake
/// --explore` on the result.
///
/// Writes `build/gen/<project>_types.pnk` and `build/gen/<pd>_pancake.pnk`
/// (the exact text cake parsed; `fire verify` hands it to pancake2viper).
/// Returns an empty table — without touching cake — when no PD imports
/// `.pnk`.
///
/// # Errors
///
/// A missing `.pnk` file, a preprocessor or cake failure, a contract outside
/// fic's subset, or a call site that fails [`check_calls`].
pub fn load_contracts(input: &Path, fiducia: &Fiducia, env: &DataEnv) -> Result<ContractTable> {
    if !has_pancake_imports(fiducia) {
        return Ok(ContractTable::default());
    }
    // Locate the compiler before touching the filesystem, so a missing
    // toolchain is reported as such rather than as whatever fails next.
    let cake = toolchain::find_cake()?;

    let gen_dir = input.join("build").join("gen");
    fs::create_dir_all(&gen_dir)
        .with_context(|| format!("failed to create {}", gen_dir.display()))?;
    toolchain::clear_stale(&gen_dir)?;

    let header = gen_dir.join(types_pnk_name(&fiducia.system));
    fs::write(&header, types_pnk(&fiducia.system, env))
        .with_context(|| format!("failed to write {}", header.display()))?;

    let mut table = ContractTable::default();
    for pd in &fiducia.programs {
        let imports = pancake_imports(&pd.program);
        if imports.is_empty() {
            continue;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        for (_, path) in &imports {
            let file = input.join(path);
            if !file.is_file() {
                bail!(
                    "{}: Pancake import \"{}\" not found ({})",
                    pd.program.filename,
                    path.display(),
                    file.display()
                );
            }
            files.push(file);
        }
        let preprocessed =
            toolchain::preprocess(&pd.pd_name, &files, &[input, &gen_dir], &gen_dir)?;
        let listing = toolchain::explore(&cake, &preprocessed)?;
        let text = fs::read_to_string(&preprocessed)
            .with_context(|| format!("failed to read {}", preprocessed.display()))?;
        table.insert_pd(pd, &listing, &text)?;
    }

    eprintln!(
        "  \u{2713} Summarised {} Pancake function(s) in {} PD(s) via cake --explore",
        table.function_count(),
        table.pds.len()
    );
    Ok(table)
}

/// Build the table from captured explorer listings instead of running cake:
/// `listing(pd_name)` returns `(explorer stdout, preprocessed source)` for
/// each PD that imports `.pnk`. Used by tests that must run without cake.
///
/// # Errors
///
/// As [`load_contracts`], minus the toolchain failures.
pub fn contracts_from_explore(
    fiducia: &Fiducia,
    mut listing: impl FnMut(&str) -> Result<(String, String)>,
) -> Result<ContractTable> {
    let mut table = ContractTable::default();
    for pd in &fiducia.programs {
        if pancake_imports(&pd.program).is_empty() {
            continue;
        }
        let (explore_stdout, preprocessed) = listing(&pd.pd_name)?;
        table.insert_pd(pd, &explore_stdout, &preprocessed)?;
    }
    Ok(table)
}

impl ContractTable {
    /// Decode one PD's listing, build its contracts and check its call sites.
    fn insert_pd(
        &mut self,
        pd: &PdProgram,
        explore_stdout: &str,
        preprocessed: &str,
    ) -> Result<()> {
        let program = explore::decode(explore_stdout).with_context(|| {
            format!(
                "{}: decoding the Pancake program of `{}`",
                pd.program.filename, pd.pd_name
            )
        })?;
        let exported = exported_functions(preprocessed);

        let mut functions = HashMap::new();
        for f in &program.functions {
            let contract = FnContract::from_function(f)
                .map_err(|e| anyhow!("{}: Pancake contract error: {e}", pd.program.filename))?;
            functions.insert(f.name.clone(), contract);
        }
        let aliases: HashSet<String> = pancake_imports(&pd.program)
            .into_iter()
            .map(|(alias, _)| alias.to_string())
            .collect();

        check_calls(pd, &aliases, &program, &functions, &exported)?;
        self.pds
            .insert(pd.pd_name.clone(), PdContracts { aliases, functions });
        Ok(())
    }
}

/// Check every Pancake call site of a program against its Pancake program:
/// the callee exists, is exported, is not reserved, takes that many
/// arguments, has a deterministic summary when its value is used, and is
/// pure when used in a guard (the C if-chain may evaluate a guard more than
/// once, and UPPAAL guards must be side-effect free).
fn check_calls(
    pd: &PdProgram,
    aliases: &HashSet<String>,
    program: &PancakeProgram,
    contracts: &HashMap<String, FnContract>,
    exported: &HashSet<String>,
) -> Result<()> {
    let file = &pd.program.filename;
    for site in collect_calls(&pd.program) {
        let alias = &site.call.alias;
        let name = &site.call.fn_name;
        if !aliases.contains(alias) {
            continue;
        }
        let Some(func) = program.function(name) else {
            bail!(
                "{file}: `{alias}.{name}` is not defined in the Pancake program of `{}` \
                 (its .pnk imports: {})",
                pd.pd_name,
                pancake_imports(&pd.program)
                    .iter()
                    .map(|(_, p)| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        };
        if RESERVED_NAMES.contains(&name.as_str())
            || RESERVED_PREFIXES.iter().any(|p| name.starts_with(p))
        {
            bail!(
                "{file}: Pancake function `{name}` clashes with a symbol of the generated unit \
                 or the Pancake runtime (reserved: {}, prefixes {}) — rename it",
                RESERVED_NAMES.join(", "),
                RESERVED_PREFIXES.join(", ")
            );
        }
        if !exported.contains(name) {
            bail!(
                "{file}: `{alias}.{name}` is called from Fiducia but `{name}` is not declared \
                 `export fun` — only exported Pancake functions are callable from the generated C"
            );
        }
        let contract = &contracts[name];
        if site.call.args.len() != contract.params.len() {
            bail!(
                "{file}: `{alias}.{name}` takes {} argument(s) but is called with {}",
                contract.params.len(),
                site.call.args.len()
            );
        }
        match site.usage {
            Usage::Statement => {}
            Usage::Value => {
                if contract.summary.is_none() && contract.nondet.is_none() {
                    bail!(
                        "{file}: the value of `{alias}.{name}(…)` is used, but `{name}`'s contract \
                         neither fixes `retval` (`ensures retval == …`) nor bounds it to a finite \
                         set or range; fic cannot summarise its return value for the UPPAAL model"
                    );
                }
            }
            Usage::Guard => {
                if let Some(effect) = contract.effects.first() {
                    bail!(
                        "{file}: `{alias}.{name}` is used in a guard but writes the shared ghost \
                         field `{}` ({}); guards must have no effect",
                        effect.field,
                        effect.clause
                    );
                }
                if contract.summary.is_none() {
                    if contract.nondet.is_some() {
                        bail!(
                            "{file}: `{alias}.{name}` is used in a guard but its contract only bounds \
                             `retval` non-deterministically; guards need a deterministic \
                             `ensures retval == …` — assign the value in an event and guard on the variable"
                        );
                    }
                    bail!(
                        "{file}: `{alias}.{name}` is used in a guard but `{name}` has no deterministic \
                         `ensures retval == …` clause; fic cannot summarise it for the UPPAAL model"
                    );
                }
            }
        }
        if site.usage == Usage::Guard {
            if let Some(why) = &func.impurity {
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
    use super::*;
    use crate::ast::PdProgram;
    use crate::parser::{parse_program, parse_system};
    use crate::pass::data::check_data;

    const LISTING: &str = r#"# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func say_ping ()
   (seq
      (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x1))
      (return (Const 0x0))))

(1 func tally ((r : 1))
   (seq
      (seq (annot "location" "(9:4 9:35)") (annot "@" " requires 0 <= r && r < 5 "))
      (seq (annot "location" "(10:4 10:34)") (annot "@" " ensures retval == r + 1 "))
      (return (Add (Var local r) (Const 0x1)))))

(1 func keep_playing ((r : 1))
   (seq
      (annot "@" " requires 0 <= r ")
      (annot "@" " ensures retval == (r < 5 ? 1 : 0) ")
      (return (Less (Var local r) (Const 0x5)))))

(1 func poll ()
   (seq
      (annot "@" " ensures 0 <= retval && retval <= 1 ")
      (return (Const 0x0))))

(1 func hidden ((r : 1))
   (seq
      (annot "@" " ensures retval == r ")
      (return (Var local r))))
"#;

    const SOURCE: &str = "export fun 1 say_ping() { return 0; }\nexport fun 1 tally(1 r) { return r + 1; }\n\
                          export fun 1 keep_playing(1 r) { return r < 5; }\nexport fun 1 poll() { return 0; }\n\
                          fun 1 hidden(1 r) { return r; }\n";

    fn project(fi: &str) -> Fiducia {
        let system = parse_system("const ROUNDS: int = 5;\nProtectionDomain ping(100);").unwrap();
        let program = parse_program(fi).unwrap();
        Fiducia {
            system,
            programs: vec![PdProgram {
                pd_name: "ping".to_string(),
                program,
            }],
        }
    }

    fn load(fi: &str) -> Result<ContractTable> {
        contracts_from_explore(&project(fi), |_| {
            Ok((LISTING.to_string(), SOURCE.to_string()))
        })
    }

    #[test]
    fn types_header_defines_folded_constants() {
        let fiducia = project(r#"import "pingpong.pnk" as io;"#);
        let env = check_data(&fiducia).unwrap();
        let header = types_pnk(&fiducia.system, &env);
        assert!(header.contains("#define ROUNDS 5"), "{header}");
        assert!(header.contains("#ifndef FIC_FIC_TYPES_PNK"), "{header}");
        assert!(!header.contains("#include"), "{header}");
        assert_eq!(types_pnk_name(&fiducia.system), "fic_types.pnk");
    }

    #[test]
    fn no_pancake_imports_means_an_empty_table() {
        let fiducia = project(r#"import "pingpong.h" as io;"#);
        assert!(!has_pancake_imports(&fiducia));
        let table = contracts_from_explore(&fiducia, |_| unreachable!()).unwrap();
        assert!(table.is_empty());
    }

    #[test]
    fn valid_program_loads_and_resolves_calls() {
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
        assert_eq!(table.function_count(), 6);
        let tally = table.contract("ping", "io", "tally").unwrap();
        assert!(tally.summary.is_some());
        assert!(table.contract("ping", "io", "nope").is_none());
        assert!(table.contract("ping", "eth", "tally").is_none());
    }

    #[test]
    fn unknown_unexported_and_arity_errors() {
        let err = load(r#"import "pingpong.pnk" as io; evt e: io.missing();"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("`io.missing` is not defined"), "{err}");

        let err = load(r#"import "pingpong.pnk" as io; x: int; evt e: x = io.hidden(x);"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("not declared `export fun`"), "{err}");

        let err = load(r#"import "pingpong.pnk" as io; x: int; evt e: x = io.tally(x, x);"#)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("takes 1 argument(s) but is called with 2"),
            "{err}"
        );
    }

    #[test]
    fn value_uses_need_a_summary_and_guards_need_purity() {
        // poll's range contract is a non-deterministic summary: fine as a
        // value (the model selects over the range)…
        let table = load(r#"import "pingpong.pnk" as io; x: int; evt e: x = io.poll();"#).unwrap();
        assert!(table
            .contract("ping", "io", "poll")
            .unwrap()
            .nondet
            .is_some());
        // …but not as a guard.
        let err = load(
            r#"import "pingpong.pnk" as io;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.poll()] c!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("only bounds `retval` non-deterministically"),
            "{err}"
        );
        // Calling it for effect is fine.
        load(r#"import "pingpong.pnk" as io; evt e: io.poll();"#).unwrap();

        // say_ping constrains nothing: its value cannot be used at all.
        let err = load(r#"import "pingpong.pnk" as io; x: int; evt e: x = io.say_ping();"#)
            .unwrap_err()
            .to_string();
        assert!(err.contains("neither fixes `retval`"), "{err}");

        // say_ping is impure (FFI) and has no summary: rejected in a guard.
        let err = load(
            r#"import "pingpong.pnk" as io;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.say_ping()] c!0 -> Skip default Skip; }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("no deterministic"), "{err}");

        // A pure predicate in a guard is accepted.
        load(
            r#"import "pingpong.pnk" as io; r: int;
@bind(microkit.init) proc Init() { Skip; }
@bind(microkit.notified) proc N() { [io.keep_playing(r)] c!0 -> Skip default Skip; }"#,
        )
        .unwrap();
    }

    #[test]
    fn reserved_names_are_rejected() {
        let listing = r#"# initial pancake program
(1 func main () (return (Const 0x0)))
(1 func fic_step () (seq (annot "@" " ensures retval == 0 ") (return (Const 0x0))))
"#;
        let fiducia = project(r#"import "x.pnk" as io; evt e: io.fic_step();"#);
        let err = contracts_from_explore(&fiducia, |_| {
            Ok((
                listing.to_string(),
                "export fun 1 fic_step() { return 0; }".to_string(),
            ))
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("clashes with a symbol"), "{err}");
    }
}
