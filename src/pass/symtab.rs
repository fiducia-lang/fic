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
//! Duplicate diagnostics are emitted here only for the kinds no other
//! pass checks: memory regions, protection domains, channels (system
//! scope) and variables, events, processes (program scope). Structs and
//! consts (`pass::data`) and mappings (`pass::resolve`) keep their existing
//! checks so nothing is reported twice; those move here when the passes
//! migrate onto the table.

use std::ops::Range;

use crate::ast::Fiducia;
use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::{ProgramScope, SymbolTable, SystemScope};

/// Build the project's symbol table.
///
/// The first declaration of a name is kept; every later one is reported.
///
/// # Errors
///
/// One diagnostic per duplicate memory region, protection domain, channel,
/// program variable, event, or process, pointing at the later declaration.
pub fn build(fiducia: &Fiducia) -> Result<SymbolTable<'_>, Diagnostics> {
    let mut errors = Vec::new();
    let system = &fiducia.system;
    let file = &system.filename;

    let mut scope = SystemScope::new(system);
    for decl in &system.structs {
        scope.declare_struct(decl); // duplicates: pass::data
    }
    for decl in &system.consts {
        scope.declare_const(decl); // duplicates: pass::data
    }
    for decl in &system.memory_regions {
        if scope.declare_mr(decl).is_some() {
            errors.push(duplicate("memory region", &decl.name, &decl.span, file));
        }
    }
    for decl in &system.protection_domains {
        if scope.declare_pd(decl).is_some() {
            errors.push(duplicate("protection domain", &decl.name, &decl.span, file));
        }
    }
    for decl in &system.channels {
        if scope.declare_chan(decl).is_some() {
            errors.push(duplicate("channel", &decl.name, &decl.span, file));
        }
    }

    let mut table = SymbolTable::new(scope);
    for pd_program in &fiducia.programs {
        let program = &pd_program.program;
        let file = &program.filename;
        let pd = table.system().pd(&pd_program.pd_name);

        let mut scope = ProgramScope::new(program, pd);
        for decl in &program.structs {
            scope.declare_struct(decl); // duplicates: pass::data
        }
        for decl in &program.mappings {
            scope.declare_mapping(decl); // duplicates: pass::resolve
        }
        for decl in &program.vars {
            if scope.declare_var(decl).is_some() {
                errors.push(duplicate("variable", &decl.var_name, &decl.span, file));
            }
        }
        for decl in &program.events {
            if scope.declare_event(decl).is_some() {
                errors.push(duplicate("event", &decl.name, &decl.span, file));
            }
        }
        for decl in &program.processes {
            if scope.declare_process(decl).is_some() {
                errors.push(duplicate("process", &decl.name, &decl.span, file));
            }
        }
        table.declare_program(&pd_program.pd_name, scope);
    }

    Diagnostics::finish(errors, table)
}

/// A "declared more than once" diagnostic at the later declaration.
fn duplicate(kind: &str, name: &str, span: &Range<usize>, filename: &str) -> Diagnostic {
    Diagnostic::at(
        format!("{kind} '{name}' declared more than once"),
        span.clone(),
        filename.to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::PdProgram;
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

    fn messages(err: &Diagnostics) -> String {
        err.to_string()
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
        let table = build(&fiducia).expect("no duplicates");

        assert!(table.system().mr("buf").is_some());
        assert!(table.system().chan("link").is_some());
        assert!(table.system().struct_decl("Slot").is_some());
        assert!(table.system().const_decl("N").is_some());

        let scope = table.scope("client").expect("client program registered");
        assert_eq!(scope.program().own_pd().map(|pd| pd.priority), Some(100));
        assert!(scope.mapping("m").is_some());
        assert!(scope.var("counter").is_some());
        assert!(scope.event("tick").is_some());
        assert!(scope.process("Init").is_some());
        assert!(
            scope.struct_decl("Slot").is_some(),
            "falls back to the system struct"
        );
    }

    #[test]
    fn program_without_a_matching_pd_has_no_own_pd() {
        let fiducia = project(FIS, &[("orphan", "")]);
        let table = build(&fiducia).expect("not a duplicate-name problem");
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
        let err = build(&fiducia).expect_err("three duplicates");
        let text = messages(&err);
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
        let second_buf = fis.rfind("MemoryRegion buf").unwrap();
        let second_a = fis.rfind("ProtectionDomain a").unwrap();
        let second_link = fis.rfind("Chan link").unwrap();
        let mut spans: Vec<(usize, &str)> = err
            .0
            .iter()
            .map(|d| (d.span().start, d.filename().unwrap_or("")))
            .collect();
        spans.sort_unstable();
        for (start, filename) in &spans {
            assert_eq!(*filename, "system.fis");
            assert!(
                [second_buf, second_a, second_link]
                    .iter()
                    .any(|&second| *start <= second && second < *start + 40),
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
        let err = build(&fiducia).expect_err("three duplicates");
        let text = messages(&err);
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
    fn kinds_checked_by_other_passes_are_not_reported_here() {
        // Duplicate struct + const (pass::data) and mapping (pass::resolve):
        // the table keeps the first of each and stays silent.
        let fis = "struct S { a: byte; }
                   struct S { b: byte; }
                   const N: uint32 = 1;
                   const N: uint32 = 2;
                   MemoryRegion buf(0x1000);
                   ProtectionDomain p(100);";
        let fi = r#"Mapping m(buf, "rw");
                    Mapping m(buf, "r");"#;
        let fiducia = project(fis, &[("p", fi)]);
        let table = build(&fiducia).expect("no diagnostics from the declare phase");
        assert_eq!(
            table.system().const_decl("N").map(|c| c.span.start),
            Some(fis.find("const N").unwrap())
        );
        assert!(table.scope("p").unwrap().mapping("m").is_some());
    }

    #[test]
    fn same_name_across_kinds_is_legal() {
        let fis = "MemoryRegion a(0x1000);
                   ProtectionDomain a(100);
                   ProtectionDomain b(101);
                   Chan a = a --> b;";
        let fiducia = project(fis, &[]);
        let table = build(&fiducia).expect("names are grouped by kind");
        assert!(table.system().mr("a").is_some());
        assert!(table.system().pd("a").is_some());
        assert!(table.system().chan("a").is_some());
    }
}
