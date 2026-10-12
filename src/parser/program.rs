//! Parser for Fiducia Program Implementation (`.fi`) files.
//!
//! Implements grammar rules for parsing `.fi` files, which define per-protection-domain
//! implementations: imports of external C/Rust files, memory mappings, flat event
//! declarations (`evt`), and flat process definitions (`proc`).
//!
//! # Grammar summary
//!
//! ```text
//! program      ::= item*
//! item         ::= import_decl | mapping_decl | gvar | struct_decl | evt_decl | proc_decl
//!
//! import_decl  ::= 'import' '"' path '"' 'as' ident ';'
//! mapping_decl ::= label? 'Mapping' ident '(' ident (',' hex)? ',' string (',' bool)? ')' ';'
//! gvar         ::= ident ':' Type ';'            -- top-level global variable declaration
//! struct_decl  ::= 'struct' UIdent '{' (ident ':' Type ';')* '}'   -- program-local struct (#239)
//! evt_decl     ::= 'evt' ident carriers? ':' stmt*
//! proc_decl    ::= bind? 'proc' UIdent '(' params? ')' '{' process_body '}'
//! bind         ::= '@bind' '(' ident '.' ident (',' ident '.' ident)* ')'
//! ```
//!
//! `evt` and `proc` declarations may appear in any order; forward references
//! are resolved during name resolution.
//!
//! # Example
//!
//! ```
//! let input = r#"
//! import "eth.c" as eth;
//! Mapping ring_buffer(ring_buffer_outer, "rw", false);
//! Mapping packet_buffer(packet_buffer_outer, "rw");
//! "#;
//!
//! let program = fic::parser::parse_program(input).unwrap();
//! assert_eq!(program.imports.len(), 1);
//! assert_eq!(program.mappings.len(), 2);
//! ```

use std::path::PathBuf;

use winnow::combinator::{alt, cut_err, delimited, opt, preceded, seq};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use super::data::struct_decl;
use super::lexer::keyword;
use super::lexer::{
    bool_literal, file_path, hex, identifier, offset, reserved, string_literal, ws, Input, PResult,
};
use super::recovery::parse_with_recovery;
use super::statement::var_decl;
use super::types::security_label;
use crate::ast::{
    Address, EntryBinding, EvtDecl, Import, MappingDecl, Permission, ProcessDecl, Program,
    StructDecl, VarDecl,
};
use crate::error::Diagnostic;
use crate::parser::{parse_evt_decl, parse_process};

// ============================================================================
// Import Parsers
// ============================================================================
/// Parse external implementation and its alias declaration.
/// The import kind follows the file extension: `.c`, `.h`, `.rs`, `.pnk`.
fn import_decl(input: &mut Input<'_>) -> PResult<Import> {
    let ((path, alias), span): ((PathBuf, String), _) = seq!(
         _: (ws, reserved(keyword::IMPORT), ws),
         // After import keyword, commit
         cut_err(delimited("\"", file_path, "\""))
            .context(StrContext::Label("import path"))
            .context(StrContext::Expected(StrContextValue::Description("quoted file path (.c, .h, .rs, or .pnk)"))),
         _: cut_err((ws, reserved(keyword::AS), ws))
            .context(StrContext::Expected(StrContextValue::StringLiteral("as"))),
         cut_err(identifier.map(str::to_string))
            .context(StrContext::Label("import alias")),
         _: cut_err((ws, ';'))
            .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
    )
    .with_span()
    .parse_next(input)?;
    let _ = ws.parse_next(input);
    Ok(match path.extension().and_then(|e| e.to_str()) {
        Some("c") => Import::CFile {
            path,
            alias,
            span,
            resolved: None,
        },
        Some("h") => Import::CHeader {
            path,
            alias,
            span,
            resolved: None,
        },
        Some("rs") => Import::RustFile {
            path,
            alias,
            span,
            resolved: None,
        },
        Some("pnk") => Import::PancakeFile {
            path,
            alias,
            span,
            resolved: None,
        },
        _ => unreachable!("file_path parser only accepts .c, .h, .rs, and .pnk"),
    })
}

// ============================================================================
// Mapping Parser
// ============================================================================
/// Parse a mapping declaration
/// [High|Low]? 'Mapping' ID '(' memRegion (',' address)? ',' STRING (',' BOOL)? ')' ';'
fn mapping_decl(input: &mut Input<'_>) -> PResult<MappingDecl> {
    let (mut decl, span) = seq! {
        MappingDecl {
            security_label: opt(security_label).map(Option::unwrap_or_default),
            _: (ws, reserved(keyword::MAPPING), ws),

            // After Mapping keyword, commit
            name: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("mapping name")),
            _: cut_err((ws, '(', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral('('))),
            mem_region_offset: offset,
            mem_region: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("region name")),
            vaddr_offset: offset,
            vaddr: opt(preceded((ws, ",", ws), hex.map(Address::from))),
            _: (ws, ",", ws),
            perms: cut_err(string_literal.map(|s| Permission::from_str(s).unwrap()))
                .context(StrContext::Label("permissions"))
                .context(StrContext::Expected(StrContextValue::Description("permission string like \"rw\""))),
            cached: opt(preceded((ws, ",", ws), bool_literal)).map(|o| o.unwrap_or(true)),

            _: cut_err((ws, ')', ws, ';'))
                .context(StrContext::Expected(StrContextValue::Description("closing ')' and ';'"))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    let _ = ws.parse_next(input);
    Ok(decl)
}

// ============================================================================
// Top-level Parser
// ============================================================================

/// Dispatch type for the top-level `.fi` parser — separates parsing from
/// mutation so that `alt()` branches don't need simultaneous `&mut Program` borrows.
enum ProgramItem {
    Import(Import),
    Mapping(MappingDecl),
    Gvar(VarDecl),
    Struct(StructDecl),
    Event(EvtDecl),
    Process(ProcessDecl),
}

/// Push `decl` onto `prog.processes` and record its `@bind(...)` entry-point
/// bindings. A `(platform, entry)` pair already bound by an earlier process
/// is rejected with a [`Diagnostic`] pushed into `errors` instead of being
/// recorded again — later stages look bindings up by `(platform, entry)`,
/// never rescan `processes`, so at most one binding per pair must exist.
fn record_process(
    prog: &mut Program,
    decl: ProcessDecl,
    input: &str,
    errors: &mut Vec<Diagnostic>,
) {
    let idx = prog.processes.len();
    for b in &decl.binds {
        if let Some(prev) = prog
            .entry_bindings
            .iter()
            .find(|e| e.platform == b.platform && e.entry == b.entry)
        {
            errors.push(Diagnostic::new(
                format!(
                    "entry point '{}.{}' is bound by more than one process \
                     (already bound by '{}')",
                    b.platform, b.entry, prog.processes[prev.process].name
                ),
                b.span.clone(),
                input.to_owned(),
            ));
        } else {
            prog.entry_bindings.push(EntryBinding {
                platform: b.platform.clone(),
                entry: b.entry.clone(),
                process: idx,
            });
        }
    }
    prog.processes.push(decl);
}

/// Parse a `.fi` program implementation with error recovery.
///
/// On parse errors, skips to the next `;` and continues collecting
/// items and errors. Returns all errors if any occurred.
///
/// # Examples
///
/// ```
/// let program = fic::parser::parse_program(r#"import "eth.c" as eth;"#).unwrap();
/// assert_eq!(program.imports.len(), 1);
/// ```
///
/// ```
/// let result = fic::parser::parse_program("not valid;");
/// assert!(result.is_err());
/// ```
pub fn parse(input: &str) -> Result<Program, Vec<Diagnostic>> {
    let mut prog = Program {
        imports: Vec::new(),
        mappings: Vec::new(),
        vars: Vec::new(),
        structs: Vec::new(),
        events: Vec::new(),
        processes: Vec::new(),
        entry_bindings: Vec::new(),
        filename: String::new(),
    };

    let errors = parse_with_recovery(
        input,
        "unexpected content after program items",
        alt((
            import_decl.map(ProgramItem::Import),
            mapping_decl.map(ProgramItem::Mapping),
            var_decl.map(ProgramItem::Gvar),
            struct_decl.map(ProgramItem::Struct),
            parse_evt_decl.map(ProgramItem::Event),
            parse_process.map(ProgramItem::Process),
        ))
        .context(StrContext::Label("program item")),
        |item, errors| match item {
            ProgramItem::Import(i) => prog.imports.push(i),
            ProgramItem::Mapping(m) => prog.mappings.push(m),
            ProgramItem::Gvar(v) => prog.vars.push(v),
            ProgramItem::Struct(s) => prog.structs.push(s),
            ProgramItem::Event(decl) => prog.events.push(decl),
            ProgramItem::Process(decl) => record_process(&mut prog, decl, input, errors),
        },
    );

    if errors.is_empty() {
        Ok(prog)
    } else {
        Err(errors)
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::SecurityLabel;

    #[test]
    fn test_parse_import_c_file() {
        let input = r#"import "eth.c" as eth;"#;
        let mut input = winnow::stream::LocatingSlice::new(input);
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::CFile { path, alias, .. } => {
                assert_eq!(path.to_str(), Some("eth.c"));
                assert_eq!(alias, "eth");
            }
            _ => panic!("Expected CFile import"),
        }
    }

    #[test]
    fn test_parse_import_pancake_file_with_span() {
        let src = r#"import "uart.pnk" as uart;"#;
        let mut input = winnow::stream::LocatingSlice::new(src);
        let result = import_decl(&mut input).unwrap();
        match &result {
            Import::PancakeFile {
                path, alias, span, ..
            } => {
                assert_eq!(path.to_str(), Some("uart.pnk"));
                assert_eq!(alias, "uart");
                assert_eq!(*span, 0..src.len());
            }
            _ => panic!("Expected PancakeFile import"),
        }
        assert_eq!(result.alias(), "uart");
        assert_eq!(result.path().to_str(), Some("uart.pnk"));
    }

    #[test]
    fn test_parse_import_rust_file() {
        let input = r#"import "driver.rs" as driver;"#;
        let mut input = winnow::stream::LocatingSlice::new(input);
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::RustFile { path, alias, .. } => {
                assert_eq!(path.to_str(), Some("driver.rs"));
                assert_eq!(alias, "driver");
            }
            _ => panic!("Expected RustFile import"),
        }
    }

    #[test]
    fn test_parse_mapping_with_cached() {
        let input = r#"Mapping ring_buffer(ring_buffer_outer, "rw", false);"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert_eq!(result.name, "ring_buffer");
        assert_eq!(result.mem_region, "ring_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert!(!result.cached);
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mapping_without_cached() {
        let input = r#"Mapping packet_buffer(packet_buffer_outer, "rw");"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert_eq!(result.name, "packet_buffer");
        assert_eq!(result.mem_region, "packet_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert!(result.cached);
    }

    #[test]
    fn test_parse_mapping_with_security_label() {
        let input = r#"High Mapping secret_buffer(secret_region, "r");"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert_eq!(result.name, "secret_buffer");
        assert_eq!(result.security_label, SecurityLabel::High);
    }

    #[test]
    fn test_parse_program() {
        let input = r#"
import "eth.c" as eth;

Mapping ring_buffer(ring_buffer_outer, "rw", false);
Mapping packet_buffer(packet_buffer_outer, "rw");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 2);
    }

    #[test]
    fn test_parse_empty_program() {
        let input = "";
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 0);
        assert_eq!(result.mappings.len(), 0);
    }

    #[test]
    fn test_parse_program_with_comments() {
        let input = r#"
// This is a line comment
import "eth.c" as eth;

/* This is a block comment */
Mapping buffer(region, "rw");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 1);
    }

    #[test]
    fn test_parse_multiple_c_imports() {
        let input = r#"
import "eth.c" as eth;
import "uart.c" as uart;
import "gpio.c" as gpio;
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 3);
        match &result.imports[0] {
            Import::CFile { path, alias, .. } => {
                assert_eq!(path, "eth.c");
                assert_eq!(alias, "eth");
            }
            _ => panic!("Expected CFile import"),
        }
        match &result.imports[2] {
            Import::CFile { path, alias, .. } => {
                assert_eq!(path, "gpio.c");
                assert_eq!(alias, "gpio");
            }
            _ => panic!("Expected CFile import"),
        }
    }

    #[test]
    fn test_parse_mapping_all_permissions() {
        // Test different permission strings, including reordered variants
        let inputs = [
            r#"Mapping m1(region, "r");"#,
            r#"Mapping m2(region, "rw");"#,
            r#"Mapping m3(region, "rx");"#,
            r#"Mapping m4(region, "rwx");"#,
            r#"Mapping m5(region, "wr");"#,
            r#"Mapping m6(region, "xr");"#,
            r#"Mapping m7(region, "xwr");"#,
            r#"Mapping m8(region, "x");"#,
            r#"Mapping m9(region, "wx");"#,
            r#"Mapping m10(region, "xw");"#,
        ];
        let expected_perms = [
            Permission::R,
            Permission::RW,
            Permission::RX,
            Permission::RWX,
            Permission::RW,
            Permission::RX,
            Permission::RWX,
            Permission::X,
            Permission::WX,
            Permission::WX,
        ];

        for (input, expected) in inputs.iter().zip(expected_perms.iter()) {
            let mut remaining = winnow::stream::LocatingSlice::new(*input);
            let result = mapping_decl(&mut remaining).unwrap();
            assert_eq!(result.perms, *expected, "failed for: {input}");
        }
    }

    #[test]
    fn test_parse_mapping_cached_true() {
        let input = r#"Mapping buffer(region, "rw", true);"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert!(result.cached);
    }

    #[test]
    fn test_parse_low_security_label() {
        let input = r#"Low Mapping buffer(region, "rw");"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mixed_security_labels() {
        let input = r#"
High Mapping secret(high_region, "rw");
Low Mapping public(low_region, "r");
Mapping unlabelled(other_region, "rw");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.mappings.len(), 3);
        assert_eq!(result.mappings[0].security_label, SecurityLabel::High);
        assert_eq!(result.mappings[0].name, "secret");
        assert_eq!(result.mappings[1].security_label, SecurityLabel::Low);
        assert_eq!(result.mappings[1].name, "public");
        assert_eq!(result.mappings[2].security_label, SecurityLabel::Low); // default
        assert_eq!(result.mappings[2].name, "unlabelled");
    }

    #[test]
    fn test_constructor_block_is_a_parse_error() {
        // The `(): { ... }` constructor block was removed in #168.
        let input = r#"
Mapping ring_buffer(mr1, 0x1000, "rw");
(): {
    rbd = ring_buffer.vaddr;
}
"#;
        assert!(parse(input).is_err());
    }

    #[test]
    fn a_keyword_cannot_name_a_variable_or_a_carrier() {
        for (src, at) in [
            ("irq: int;", 0),
            ("proc P() { default: int; Skip; }", 11),
            ("evt e.|Skip: int|: ;", 7),
        ] {
            let errs = parse(src).expect_err(src);
            assert!(
                errs[0].message().contains("invalid variable name")
                    && errs[0].message().contains("not a keyword"),
                "{src}: {errs:?}"
            );
            assert_eq!(errs[0].span().start, at, "{src}");
        }
    }

    #[test]
    fn test_parse_evt_single_event() {
        let input = r#"
import "eth.c" as eth;
evt handle_irq: eth.handle_irq();
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.events.len(), 1);
        assert_eq!(result.events[0].name, "handle_irq");
    }

    #[test]
    fn test_parse_evt_multiple_events() {
        let input = r"
evt handle_irq: eth.handle_irq();
evt reset_buffer.|idx: int|: eth.reset();
evt send_frame.|pkt: int|: eth.send_frame();
";
        let result = parse(input).unwrap();
        assert_eq!(result.events.len(), 3);
        assert_eq!(result.events[0].name, "handle_irq");
        assert_eq!(result.events[1].name, "reset_buffer");
        assert_eq!(result.events[1].carriers.len(), 1);
        assert_eq!(result.events[2].name, "send_frame");
    }

    #[test]
    fn test_parse_evt_with_imports_and_mappings() {
        let input = r#"
import "eth.c" as eth;
Mapping ring_buf(rb_outer, "rw");

evt handle_irq: eth.handle_irq();
evt reset: eth.reset();

Mapping more_buf(more_outer, "r");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 2);
        assert_eq!(result.events.len(), 2);
    }

    #[test]
    fn test_parse_proc_single_process() {
        let input = r#"
import "eth.c" as eth;
proc Notified() { irq?159 -> Skip; }
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.processes.len(), 1);
        assert_eq!(result.processes[0].name, "Notified");
    }

    #[test]
    fn test_parse_proc_multiple_processes() {
        let input = r"
proc Notified()      { irq?159 -> Handle_eth(); Notified(); }
proc Handle_eth()    { handle_irq -> Skip; }
proc Reply(pkt: int) { o2d!pkt -> Skip; }
";
        let result = parse(input).unwrap();
        assert_eq!(result.processes.len(), 3);
        assert_eq!(result.processes[0].name, "Notified");
        assert_eq!(result.processes[1].name, "Handle_eth");
        assert_eq!(result.processes[2].name, "Reply");
        assert_eq!(result.processes[2].params.len(), 1);
    }

    #[test]
    fn test_parse_program_with_evts_and_procs() {
        let input = r#"
import "eth.c" as eth;
Mapping ring_buf(rb_outer, "rw");

evt handle_irq: eth.handle_irq();
evt reset:      eth.reset();

proc Notified()   { irq?159 -> Handle_eth(); Notified(); }
proc Handle_eth() { handle_irq -> Skip; }
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 1);
        assert_eq!(result.events.len(), 2);
        assert_eq!(result.processes.len(), 2);
    }

    #[test]
    fn test_parse_evt_after_proc_allowed() {
        // Forward references are fine — ordering is resolved during name resolution.
        let input = r"
proc Foo() { Skip; }
evt bad_order: eth.go();
";
        let result = parse(input);
        assert!(result.is_ok());
        let prog = result.unwrap();
        assert_eq!(prog.processes.len(), 1);
        assert_eq!(prog.events.len(), 1);
    }

    #[test]
    fn test_parse_imports_and_mappings_interleaved() {
        // Imports and mappings can be in any order
        let input = r#"
Mapping m1(r1, "rw");
import "eth.c" as eth;
Mapping m2(r2, "r");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 2);
    }

    #[test]
    fn test_parse_program_with_top_level_vars() {
        let input = r#"
import "eth.c" as eth;
counter: int;
Mapping ring_buffer(ring_buffer_outer, "rw");
ready: bool;
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 1);
        assert_eq!(result.mappings.len(), 1);
        assert_eq!(result.vars.len(), 2);
        assert_eq!(result.vars[0].var_name, "counter");
        assert_eq!(result.vars[1].var_name, "ready");
    }

    #[test]
    fn test_parse_program_local_struct() {
        let input = r#"
import "eth.c" as eth;
struct Rbd {
    data_length: uint16;
    flags: uint16;
    addr: uint32;
}
ring: Rbd;
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.structs.len(), 1);
        assert_eq!(result.structs[0].name, "Rbd");
        assert_eq!(result.structs[0].fields.len(), 3);
        assert_eq!(result.vars.len(), 1);
        assert_eq!(result.vars[0].var_name, "ring");
    }

    #[test]
    fn test_parse_mapping_with_underscores() {
        let input = r#"Mapping ring_buffer_outer(memory_region_1, "rw", false);"#;
        let mut remaining = winnow::stream::LocatingSlice::new(input);
        let result = mapping_decl(&mut remaining).unwrap();
        assert_eq!(result.name, "ring_buffer_outer");
        assert_eq!(result.mem_region, "memory_region_1");
    }

    /// Parse all `.fi` fixture files in `tests/` and verify they parse without errors.
    #[test]
    fn test_all_fi_fixtures_parse() {
        use std::fs;
        use std::path::Path;

        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        for entry in fs::read_dir(&dir).expect("failed to read tests/") {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "fi") {
                let src = fs::read_to_string(&path)
                    .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
                let result = parse(&src);
                assert!(
                    result.is_ok(),
                    "{}: {}",
                    path.display(),
                    result
                        .unwrap_err()
                        .iter()
                        .map(std::string::ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                let prog = result.unwrap();
                assert!(
                    prog.imports.len() + prog.mappings.len() > 0,
                    "{}: no imports or mappings",
                    path.display()
                );
            }
        }
    }

    #[test]
    fn entry_bindings_recorded_while_parsing() {
        let prog = parse(
            "@bind(microkit.init)\nproc Boot() { Skip; }\n\
             @bind(microkit.notified)\nproc Loop() { Skip; }",
        )
        .expect("parses");
        assert_eq!(prog.entry_bindings.len(), 2);
        let init = prog
            .entry_bindings
            .iter()
            .find(|e| e.entry == "init")
            .unwrap();
        assert_eq!(prog.processes[init.process].name, "Boot");
    }

    #[test]
    fn duplicate_entry_point_binding_is_rejected_at_parse() {
        let errs = parse(
            "@bind(microkit.notified)\nproc A() { Skip; }\n\
             @bind(microkit.notified)\nproc B() { Skip; }",
        )
        .unwrap_err();
        assert!(
            errs.iter()
                .any(|d| d.to_string().contains("bound by more than one process")),
            "got: {:?}",
            errs.iter().map(ToString::to_string).collect::<Vec<_>>()
        );
    }
}
