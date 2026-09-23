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
//! checks for now so nothing is reported twice. When the passes migrate
//! onto the table (#279, step 3) those checks and the local-struct
//! shadowing rule consolidate here, making this the single place that
//! defines what a namespace is and what a clash means.

use crate::ast::{Fiducia, PdProgram, System};
use crate::error::{Diagnostic, Diagnostics};
use crate::symtab::{Decl, ProgramScope, SymbolTable, SystemScope};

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

    let mut table = SymbolTable::new(system_scope(&fiducia.system, &mut errors));
    for pd_program in &fiducia.programs {
        let scope = program_scope(pd_program, table.system(), &mut errors);
        table.declare_program(&pd_program.pd_name, scope);
    }

    Diagnostics::finish(errors, table)
}

/// Declare every top-level `.fis` item.
fn system_scope<'s>(system: &'s System, errors: &mut Vec<Diagnostic>) -> SystemScope<'s> {
    let file = &system.filename;
    let mut scope = SystemScope::new(system);
    scope.structs.declare_all(); // duplicates: pass::data
    scope.consts.declare_all(); // duplicates: pass::data
    report(scope.mrs.declare_all(), "memory region", file, errors);
    report(scope.pds.declare_all(), "protection domain", file, errors);
    report(scope.chans.declare_all(), "channel", file, errors);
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
    scope.structs.declare_all(); // duplicates: pass::data
    scope.mappings.declare_all(); // duplicates: pass::resolve
    report(scope.vars.declare_all(), "variable", file, errors);
    report(scope.events.declare_all(), "event", file, errors);
    report(scope.processes.declare_all(), "process", file, errors);
    scope
}

/// One "declared more than once" diagnostic per later duplicate.
fn report<T: Decl>(duplicates: Vec<&T>, kind: &str, file: &str, errors: &mut Vec<Diagnostic>) {
    for decl in duplicates {
        errors.push(Diagnostic::at(
            format!("{kind} '{}' declared more than once", decl.name()),
            decl.span().clone(),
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
        let table = build(&fiducia).expect("no duplicates");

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
        let err = build(&fiducia).expect_err("three duplicates");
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
            table.system().consts.get("N").map(|c| c.span.start),
            Some(fis.find("const N").unwrap())
        );
        assert!(table.scope("p").unwrap().program().mappings.contains("m"));
    }

    #[test]
    fn same_name_across_kinds_is_legal() {
        let fis = "MemoryRegion a(0x1000);
                   ProtectionDomain a(100);
                   ProtectionDomain b(101);
                   Chan a = a --> b;";
        let fiducia = project(fis, &[]);
        let table = build(&fiducia).expect("names are grouped by kind");
        assert!(table.system().mrs.contains("a"));
        assert!(table.system().pds.contains("a"));
        assert!(table.system().chans.contains("a"));
    }
}
