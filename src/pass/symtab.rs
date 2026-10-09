//! Symbol-table construction: the *declare* phase of name handling.
//!
//! Runs once, right after every file of a project has been parsed (the
//! `.fis` and each `.fi` are parsed independently, so no name can be
//! resolved earlier), and before any other pass. It walks every top-level
//! declaration into a [`SymbolTable`] and reports the one thing a declare
//! phase can know: the same name declared twice within a scope and kind.
//! Checking that *references* name something that exists is the define
//! phase — [`pass::resolve`](crate::pass::resolve) — which stays separate,
//! as GHC's renamer is separate from its typechecker.
//!
//! This is the single place that defines what a namespace is and what a
//! clash means: every kind's duplicate diagnostic lives here — memory
//! regions, protection domains, channels, structs, consts (system scope);
//! mappings, variables, events, processes, local structs (program scope) —
//! plus the one rule across scopes, *no shadowing within a kind*: a
//! program-local struct may not reuse a system struct's name. (Duplicate
//! *fields* inside one struct are not a namespace matter and stay with the
//! struct checks.) Imports declare their alias in the program scope; each
//! imported file's exported functions form a foreign scope of their own,
//! shared by every program that imports the path — read from the
//! [`ForeignModules`] store the driver loaded, which is not part of the AST.

use crate::ast::{Fiducia, PdProgram, System};
use crate::error::{Diagnostic, Diagnostics};
use crate::foreign::ForeignModules;
use crate::symtab::{Clash, Decl, ProgramScope, SymbolTable, SystemScope};

/// Build the project's symbol table over its AST and its loaded foreign
/// modules.
///
/// The first declaration of a name is kept; every later one is reported.
///
/// # Errors
///
/// One diagnostic per duplicate declaration of any kind, pointing at the
/// later declaration, and one per program-local struct that shadows a
/// system struct.
pub fn build<'s>(
    fiducia: &'s Fiducia,
    foreign: &'s ForeignModules,
) -> Result<SymbolTable<'s>, Diagnostics> {
    let mut errors = Vec::new();

    let mut table = SymbolTable::new(system_scope(&fiducia.system, &mut errors));
    for pd_program in &fiducia.programs {
        let scope = program_scope(pd_program, table.system(), &mut errors);
        table.declare_program(&pd_program.pd_name, scope);
    }
    for module in foreign.iter() {
        let clashes = table.declare_foreign(module);
        report(clashes, &module.path.display().to_string(), &mut errors);
    }

    Diagnostics::finish(errors, table)
}

/// Declare every top-level `.fis` item.
fn system_scope<'s>(system: &'s System, errors: &mut Vec<Diagnostic>) -> SystemScope<'s> {
    let mut scope = SystemScope::new(system);
    report(scope.declare_all(), &system.filename, errors);
    scope
}

/// Declare every top-level `.fi` item of one program, attached to the
/// system PD of the same name if there is one.
fn program_scope<'s>(
    pd_program: &'s PdProgram,
    system: &SystemScope<'s>,
    errors: &mut Vec<Diagnostic>,
) -> ProgramScope<'s> {
    let program = &pd_program.program;
    let file = &program.filename;
    let mut scope = ProgramScope::new(program, system.pds.get(&pd_program.pd_name));
    report(scope.declare_all(), file, errors);
    for local in scope.structs.iter() {
        if system.structs.contains(local.name()) {
            errors.push(Diagnostic::at(
                format!(
                    "struct '{}' shadows the system struct of the same name \
                     (declared in the .fis)",
                    local.name()
                ),
                local.span().clone(),
                file.to_owned(),
            ));
        }
    }
    scope
}

/// One "declared more than once" diagnostic per clash.
fn report(clashes: Vec<Clash<'_>>, file: &str, errors: &mut Vec<Diagnostic>) {
    for clash in clashes {
        errors.push(Diagnostic::at(
            format!("{} '{}' declared more than once", clash.kind, clash.name),
            clash.span,
            file.to_owned(),
        ));
    }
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
    fn duplicate_system_declarations_are_each_reported_at_the_later_one() {
        let fis = "MemoryRegion buf(0x1000);
                   MemoryRegion buf(0x2000);
                   ProtectionDomain a(100);
                   ProtectionDomain a(101);
                   ProtectionDomain b(102);
                   Chan link = a --> b;
                   Chan link = a --> b;";
        let fiducia = project(fis, &[]);
        let err = build(&fiducia, ForeignModules::none()).expect_err("three duplicates");
        let text = err.to_string();
        assert!(
            text.contains("memory region 'buf' declared more than once"),
            "{text}"
        );
        assert!(
            text.contains("protection domain 'a' declared more than once"),
            "{text}"
        );
        assert!(
            text.contains("channel 'link' declared more than once"),
            "{text}"
        );
        assert_eq!(text.matches("declared more than once").count(), 3, "{text}");

        // Each points at the *second* declaration, in the .fis.
        let seconds = [
            fis.rfind("MemoryRegion buf").unwrap(),
            fis.rfind("ProtectionDomain a").unwrap(),
            fis.rfind("Chan link").unwrap(),
        ];
        for d in &err.0 {
            assert_eq!(d.filename(), Some("system.fis"));
            let start = d.span().start;
            assert!(
                seconds
                    .iter()
                    .any(|&second| start <= second && second < start + 40),
                "span start {start} does not sit on a second declaration"
            );
        }
    }

    #[test]
    fn duplicate_program_declarations_are_reported_in_that_file() {
        let fi = "counter: uint32;
                  counter: uint32;
                  evt tick: counter = 1;
                  evt tick: counter = 2;
                  proc Init() { Skip; }
                  proc Init() { Skip; }";
        let fiducia = project(FIS, &[("client", fi)]);
        let err = build(&fiducia, ForeignModules::none()).expect_err("three duplicates");
        let text = err.to_string();
        assert!(
            text.contains("variable 'counter' declared more than once"),
            "{text}"
        );
        assert!(
            text.contains("event 'tick' declared more than once"),
            "{text}"
        );
        assert!(
            text.contains("process 'Init' declared more than once"),
            "{text}"
        );
        assert_eq!(text.matches("declared more than once").count(), 3, "{text}");
        assert!(err.0.iter().all(|d| d.filename() == Some("client.fi")));
    }

    #[test]
    fn duplicate_structs_consts_and_mappings_are_reported_here() {
        let fis = "struct S { a: byte; }
                   struct S { b: byte; }
                   const N: uint32 = 1;
                   const N: uint32 = 2;
                   MemoryRegion buf(0x1000);
                   ProtectionDomain p(100);";
        let fi = r#"Mapping m(buf, "rw");
                    Mapping m(buf, "r");
                    struct L { a: byte; }
                    struct L { b: byte; }"#;
        let fiducia = project(fis, &[("p", fi)]);
        let err = build(&fiducia, ForeignModules::none()).expect_err("four duplicates");
        let text = err.to_string();
        for expected in [
            "struct 'S' declared more than once",
            "constant 'N' declared more than once",
            "mapping 'm' declared more than once",
            "struct 'L' declared more than once",
        ] {
            assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
        }
        assert_eq!(text.matches("declared more than once").count(), 4, "{text}");
    }

    #[test]
    fn local_struct_shadowing_a_system_struct_is_rejected() {
        let fiducia = project(
            "struct Packet { id: uint32; }",
            &[("p", "struct Packet { id: uint64; }")],
        );
        let err = build(&fiducia, ForeignModules::none()).expect_err("shadowing");
        assert_eq!(err.0.len(), 1);
        let d = &err.0[0];
        assert!(
            d.message()
                .contains("struct 'Packet' shadows the system struct of the same name"),
            "{}",
            d.message()
        );
        assert_eq!(d.filename(), Some("p.fi"));
    }

    #[test]
    fn duplicate_fields_are_not_a_namespace_matter() {
        // Same field name twice inside one struct is the struct checks' job,
        // not the symbol table's.
        let fiducia = project("struct S { a: byte; a: byte; }", &[]);
        assert!(build(&fiducia, ForeignModules::none()).is_ok());
    }

    #[test]
    fn duplicate_import_alias_is_reported() {
        let fi = r#"import "c/a.h" as dbg;
                    import "c/b.h" as dbg;"#;
        let fiducia = project(FIS, &[("client", fi)]);
        let err = build(&fiducia, ForeignModules::none()).expect_err("duplicate alias");
        assert_eq!(err.0.len(), 1);
        assert!(err.0[0]
            .message()
            .contains("import alias 'dbg' declared more than once"));
        assert_eq!(err.0[0].filename(), Some("client.fi"));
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
