//! Test support for the C backend: inline projects, run through the front
//! end to the generated files.

use std::path::PathBuf;

use anyhow::Result;

use super::{generate, CFile};

use crate::ast::{Fiducia, PdProgram};
use crate::foreign::{ForeignLang, ForeignModules};
use crate::parser::{parse_foreign, parse_program, parse_system};
use crate::pass::const_eval::eval;
use crate::pass::symtab::build;
use crate::pass::tyctx::build as build_tyctx;

/// A Fiducia project from inline sources.
pub(super) fn project(fis: &str, programs: &[(&str, &str)]) -> Fiducia {
    let system = parse_system(fis).expect("fis parses");
    let programs = programs
        .iter()
        .map(|(pd, src)| PdProgram {
            pd_name: (*pd).to_string(),
            program: parse_program(src).expect("fi parses"),
        })
        .collect();
    Fiducia { system, programs }
}

/// Symbol table, constants, typing context, then the C files.
pub(super) fn emit(fiducia: &Fiducia) -> Result<Vec<CFile>> {
    let table = build(fiducia, ForeignModules::none()).expect("symbol table");
    let env = eval(&table).expect("constant evaluation");
    let types = build_tyctx(&table, &env).expect("typing context");
    generate(&table, &env, &types)
}

/// As [`emit`], with `io.pnk` read as a Pancake module and every
/// import resolved to its written path, as the driver would.
pub(super) fn emit_with_pancake(fiducia: &mut Fiducia, pnk: &str) -> Result<Vec<CFile>> {
    let written = PathBuf::from("io.pnk");
    let mut store = ForeignModules::new();
    store.insert(
        parse_foreign(pnk, &written, written.clone(), ForeignLang::Pancake, &[])
            .expect("the Pancake source reads"),
    );
    for pd in &mut fiducia.programs {
        for import in &mut pd.program.imports {
            import.set_resolved(import.path().to_path_buf());
        }
    }
    let table = build(fiducia, &store).expect("symbol table");
    let env = eval(&table).expect("constant evaluation");
    let types = build_tyctx(&table, &env).expect("typing context");
    generate(&table, &env, &types)
}

/// A PD calling a Pancake module in all three positions: a statement, an
/// assigned value, and a guard.
pub(super) const PANCAKE_PD: &str = "x: int;\n\
     evt hello: io.say();\n\
     evt bump: x = io.inc(x);\n\
     import \"io.pnk\" as io;\n\
     @bind(microkit.init)\n\
     proc Init() { Skip; }\n\
     @bind(microkit.notified)\n\
     proc Notified() {\n\
         o2d?pkt -> Handle();\n\
         Notified();\n\
     }\n\
     proc Handle() {\n\
         hello -> bump -> Skip;\n\
         [io.more(x)] d2i!pkt -> Skip\n\
      default Skip;\n\
     }";

pub(super) fn unit<'a>(files: &'a [CFile], name: &str) -> &'a str {
    &files
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("missing generated file {name}"))
        .content
}

/// The text of one `case` in `fic_run`.
pub(super) fn run_case_of<'a>(c: &'a str, member: &str) -> &'a str {
    let run = c
        .split("static void fic_run(enum fic_loc_t at) {")
        .nth(1)
        .unwrap();
    let start = run
        .find(&format!("case {member}:"))
        .unwrap_or_else(|| panic!("no case for {member}"));
    let rest = &run[start..];
    let end = rest[5..].find("case ").map_or(rest.len(), |i| i + 5);
    &rest[..end]
}

/// The text of `notified()`.
pub(super) fn notified_of(c: &str) -> &str {
    c.split("void notified(microkit_channel ch) {")
        .nth(1)
        .unwrap()
}

pub(super) const FORWARDER_FIS: &str = "ProtectionDomain a(10);\n\
                             ProtectionDomain b(20);\n\
                             ProtectionDomain dd(30);\n\
                             Chan o2d = a <-> dd;\n\
                             Chan d2i = dd <-> b;";
