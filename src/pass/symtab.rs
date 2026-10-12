//! Symbol-table construction: every top-level declaration indexed by name
//! into a [`SymbolTable`], for the passes that still look names up there
//! (`resolve`, `const_eval`, `tyctx`). The first declaration of a name wins;
//! duplicates and a local struct shadowing a system struct are `rast`'s to
//! reject. Imports declare their alias in the program scope; each imported
//! file's exported functions form a foreign scope of their own, read from
//! the [`ForeignModules`] store the driver loaded.

use crate::ast::{Fiducia, PdProgram, System};
use crate::error::Diagnostics;
use crate::foreign::ForeignModules;
use crate::symtab::{ProgramScope, SymbolTable, SystemScope};

/// Build the project's symbol table over its AST and its loaded foreign
/// modules.
///
/// # Errors
///
/// None today: duplicates are `rast`'s to report.
pub fn build<'s>(
    fiducia: &'s Fiducia,
    foreign: &'s ForeignModules,
) -> Result<SymbolTable<'s>, Diagnostics> {
    let mut table = SymbolTable::new(system_scope(&fiducia.system));
    for pd_program in &fiducia.programs {
        let scope = program_scope(pd_program, table.system());
        table.declare_program(&pd_program.pd_name, scope);
    }
    for module in foreign.iter() {
        table.declare_foreign(module);
    }
    Ok(table)
}

/// Declare every top-level `.fis` item.
fn system_scope(system: &System) -> SystemScope<'_> {
    let mut scope = SystemScope::new(system);
    scope.declare_all();
    scope
}

/// Declare every top-level `.fi` item of one program, attached to the
/// system PD of the same name if there is one.
fn program_scope<'s>(pd_program: &'s PdProgram, system: &SystemScope<'s>) -> ProgramScope<'s> {
    let mut scope = ProgramScope::new(&pd_program.program, system.pds.get(&pd_program.pd_name));
    scope.declare_all();
    scope
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_program, parse_system};

    /// A project from inline sources, with filenames set as `main::parse` does.
    fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
        let mut system = parse_system(fis).expect("fis parses");
        system.filename = "system.fis".to_owned();
        let programs = programs
            .iter()
            .map(|(pd, src)| {
                let mut program = parse_program(src).expect("fi parses");
                program.filename = format!("{pd}.fi");
                PdProgram {
                    pd_name: (*pd).to_owned(),
                    program,
                }
            })
            .collect();
        Fiducia { system, programs }
    }

    const FIS: &str = "
        struct Slot { tag: byte; }
        const N: uint32 = 4;
        MemoryRegion buf(0x1000);
        ProtectionDomain client(100);
        ProtectionDomain server(200);
        Chan link = client <-> server;
    ";

    const CLIENT_FI: &str = r#"
        Mapping m(buf, "rw");
        counter: uint32;
        evt tick: counter = counter + 1;
        proc Init() { Skip; }
    "#;

    #[test]
    fn builds_both_scopes_and_attaches_the_pd() {
        let fiducia = project(FIS, &[("client", CLIENT_FI)]);
        let table = build(&fiducia, ForeignModules::none()).expect("no duplicates");

        assert!(table.system().mrs.contains("buf"));
        assert!(table.system().chans.contains("link"));
        assert!(table.system().structs.contains("Slot"));
        assert!(table.system().consts.contains("N"));

        let scope = table.scope("client").expect("client program registered");
        assert_eq!(scope.program().own_pd().map(|pd| pd.priority), Some(100));
        assert!(scope.program().mappings.contains("m"));
        assert!(scope.program().vars.contains("counter"));
        assert!(scope.program().events.contains("tick"));
        assert!(scope.program().processes.contains("Init"));
        assert!(
            scope.struct_decl("Slot").is_some(),
            "falls back to the system struct"
        );
    }

    #[test]
    fn program_without_a_matching_pd_has_no_own_pd() {
        let fiducia = project(FIS, &[("orphan", "")]);
        let table = build(&fiducia, ForeignModules::none()).expect("not a duplicate-name problem");
        let scope = table.scope("orphan").expect("registered regardless");
        assert!(scope.program().own_pd().is_none());
    }

    #[test]
    fn duplicate_fields_are_not_a_namespace_matter() {
        // Same field name twice inside one struct is the struct checks' job,
        // not the symbol table's.
        let fiducia = project("struct S { a: byte; a: byte; }", &[]);
        assert!(build(&fiducia, ForeignModules::none()).is_ok());
    }

    #[test]
    fn foreign_modules_are_indexed_by_path() {
        use crate::foreign::{ForeignLang, ForeignType};
        use crate::parser::parse_foreign;
        use std::path::{Path, PathBuf};

        let mut fiducia = project(FIS, &[("client", r#"import "c/dbg.h" as dbg;"#)]);
        fiducia.programs[0].program.resolve_imports_as_written();
        let mut foreign = ForeignModules::new();
        foreign.insert(
            parse_foreign(
                "void print(int v);",
                Path::new("c/dbg.h"),
                PathBuf::from("c/dbg.h"),
                ForeignLang::C,
                &[],
            )
            .expect("libclang must be installed to run these tests"),
        );
        let table = build(&fiducia, &foreign).expect("no duplicates");
        let scope = table.scope("client").unwrap();
        let print = scope.foreign("dbg", "print").expect("exported");
        assert_eq!(print.ret, ForeignType::Void);
        assert_eq!(print.params.len(), 1);
        assert_eq!(print.params[0].ty, ForeignType::Scalar("int".to_owned()));
        assert_eq!(print.params[0].name.as_deref(), Some("v"));
    }

    #[test]
    fn same_name_across_kinds_is_legal() {
        let fis = "MemoryRegion a(0x1000);
                   ProtectionDomain a(100);
                   ProtectionDomain b(101);
                   Chan a = a --> b;";
        let fiducia = project(fis, &[]);
        let table = build(&fiducia, ForeignModules::none()).expect("names are grouped by kind");
        assert!(table.system().mrs.contains("a"));
        assert!(table.system().pds.contains("a"));
        assert!(table.system().chans.contains("a"));
    }
}
