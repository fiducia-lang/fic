//! Parser for Fiducia Program Implementation (`.fi`) files.
//!
//! Implements grammar rules for parsing `.fi` files, which define per-protection-domain
//! implementations: imports of external C/Rust files, memory mappings, a constructor
//! block, flat event declarations (`evt`), and flat process definitions (`proc`).
//!
//! # Grammar summary
//!
//! ```text
//! program      ::= item*
//! item         ::= import_decl | mapping_decl | constructor_block | gvar
//!                | evt_decl   | proc_decl
//!
//! import_decl  ::= 'import' '"' path '"' 'as' ident ';'
//! mapping_decl ::= label? 'Mapping' ident '(' ident (',' hex)? ',' string (',' bool)? ')' ';'
//! gvar         ::= ident ':' Type ';'            -- top-level global variable declaration
//! constructor  ::= '()' ':' '{' assign* '}'
//! assign       ::= ident '=' rhs ';'             -- constructor-block assignment
//! rhs          ::= ident '.' ('vaddr'|'paddr'|'size')   -- MappingField -> SDF setvar
//!                | <anything up to ';'>                  -- Opaque -> runtime init only
//! evt_decl     ::= 'evt' ident carriers? ':' stmt*
//! proc_decl    ::= 'proc' UIdent '(' params? ')' '{' process_body '}'
//! ```
//!
//! `evt` declarations must precede all `proc` definitions within a file;
//! a diagnostic is emitted if an `evt` appears after a `proc`.
//!
//! # Example
//!
//! ```
//! let input = r#"
//! import "eth.c" as eth;
//! Mapping ring_buffer(ring_buffer_outer, "rw", false);
//! Mapping packet_buffer(packet_buffer_outer, "rw");
//! (): {
//!     rbd = ring_buffer.vaddr;
//!     tbd = ring_buffer.vaddr + OFFSET; // Opaque — not a setvar
//! }
//! "#;
//!
//! let program = fic::parser::parse_program(input).unwrap();
//! assert_eq!(program.imports.len(), 1);
//! assert_eq!(program.mappings.len(), 2);
//! assert_eq!(program.constructor.len(), 2);
//! ```

use std::ops::Range;
use std::path::PathBuf;

use serde::Serialize;
use winnow::combinator::{alt, cut_err, delimited, opt, preceded, repeat};
use winnow::combinator::{eof, seq, terminated};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;
use winnow::token;

use super::ast::Program;
use super::event::CompEventDecl;
use super::infoflow::{security_label, SecurityLabel};
use super::lexer::keyword;
use super::lexer::{
    bool_literal, file_path, hex, identifier, offset_of, reserved, string_literal, ws, PResult,
};
use super::process::ProcessDecl;
use super::statement::{var_decl, VarDecl};
use super::types::{Address, Permission};
use crate::error::Diagnostic;
use crate::parser::{parse_event_decl, parse_process};

/// An import declaration referencing an external implementation file.
///
/// ## `import` Declaration (`.fi`)
///
/// Imports an external C or Rust source file and binds it to a local alias.
///
/// ```text
/// import "path/to/file.c"  as alias;
/// import "path/to/file.rs" as alias;
/// ```
///
/// Only `.c` and `.rs` extensions are accepted.
/// The alias is used to call functions from the imported file at runtime.
///
/// ```text
/// import "eth.c"    as eth;
/// import "driver.rs" as drv;
/// ```
#[derive(Debug, Clone, Serialize)]
pub enum Import {
    /// Import a C file: `import "eth.c" as eth`
    CFile {
        /// Path to the C source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
    /// Import a Rust file: `import "foo.rs" as foo`
    RustFile {
        /// Path to the Rust source file.
        path: PathBuf,
        /// Local alias for the import.
        alias: String,
    },
}

/// Memory mapping declaration.
///
/// ## `Mapping` Declaration (`.fi`)
///
/// Maps a declared memory region into this protection domain's virtual address space.
///
/// ```text
/// [High|Low] Mapping name(memRegion [, vaddr], "perms" [, cached]);
/// ```
///
/// | Parameter   | Type    | Required | Default | Description |
/// |-------------|---------|----------|---------|-------------|
/// | `memRegion` | ident   | yes      | —       | Name of a `MemoryRegion` declared in the `.fis` file |
/// | `vaddr`     | hex     | no       | auto    | Virtual address; auto-allocated if omitted |
/// | `"perms"`   | string  | yes      | —       | Permission string: `"r"`, `"rw"`, `"rx"`, `"rwx"`, `"x"`, `"wx"` |
/// | `cached`    | bool    | no       | false   | Whether the mapping uses the CPU cache |
///
/// The security label must be ≥ the mapped region's label (no `High`→`Low` downgrade).
///
/// ```text
/// Mapping ring_buf(ring_buffer_outer, 0x3_000_000, "rw");         // fixed vaddr
/// Mapping pkt_buf(packet_buffer_outer, "rw", true);               // auto vaddr, cached
/// High Mapping secret(high_region, "r");                          // High mapping
/// Low  Mapping io(mmio_region, 0x2_000_000, "rw", false);        // uncached MMIO
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct MappingDecl {
    /// Information flow security label (defaults to `Low`).
    pub security_label: SecurityLabel,
    /// Mapping name.
    pub name: String,
    /// Name of the memory region to map.
    pub mem_region: String,
    /// Optional fixed virtual address.
    pub vaddr: Option<Address>,
    /// Access permissions (r, rw, rx, rwx, etc.).
    pub perms: Permission,
    /// Whether the mapping is cached.
    pub cached: bool,
    /// Byte offset of `mem_region` identifier in the source.
    pub mem_region_offset: usize,
    /// Byte offset of the vaddr value (or closing paren if absent).
    pub vaddr_offset: usize,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// Which field of a mapping is referenced in a constructor assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarField {
    /// Virtual base address of the mapping.
    Vaddr,
    /// Physical base address of the underlying memory region.
    Paddr,
    /// Size in bytes of the underlying memory region.
    Size,
}

/// Right-hand side of a constructor assignment.
#[derive(Debug, Clone, Serialize)]
pub enum AssignRhs {
    /// `mapping_name.vaddr` / `.paddr` / `.size` — lowered to a SDF `setvar`.
    MappingField {
        /// Name of the mapping being accessed.
        mapping: String,
        /// Which address/size field is referenced.
        field: VarField,
    },
    /// Complex or unrecognised expression — parsed but not lowered.
    Opaque,
}

/// One assignment inside the `(): { ... }` constructor block.
///
/// ## Constructor Block (`.fi`)
///
/// The optional constructor block runs once at boot time to initialise global variables.
///
/// ```text
/// (): {
///     varName = mapping.vaddr;
///     varName = mapping.paddr;
///     varName = mapping.size;
///     varName = <expr>;        // opaque — arbitrary runtime expression
/// }
/// ```
///
/// Assignments whose right-hand side is exactly `mapping.field` (with no arithmetic)
/// are lowered to SDF `setvar` entries — the Microkit loader patches the named ELF
/// symbol before the PD starts, so the variable holds the correct address at `main()`.
///
/// | Field          | Value |
/// |----------------|-------|
/// | `mapping.vaddr` | virtual base address of the mapping |
/// | `mapping.paddr` | physical base address of the underlying region |
/// | `mapping.size`  | size in bytes of the underlying region |
///
/// Any expression beyond a bare field access (e.g. `buf.vaddr + offset`) is treated
/// as **opaque** — it is not emitted as a `setvar` and must be handled by the PD's
/// own initialisation code.
///
/// ```text
/// (): {
///     ring_base  = ring_buf.vaddr;              // setvar
///     ring_phys  = ring_buf.paddr;              // setvar
///     ring_size  = ring_buf.size;               // setvar
///     tbd        = ring_buf.vaddr + 0x400;      // opaque — runtime only
/// }
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct ConstructorAssign {
    /// ELF symbol name to patch.
    pub var: String,
    /// Right-hand side expression.
    pub rhs: AssignRhs,
    /// Byte span of this statement in the source.
    pub span: Range<usize>,
}

// ============================================================================
// Import Parsers
// ============================================================================
/// Parse external implementation and its alias declaration
/// Differentiates between `CFile` (.c) and `RustFile` (.rs) based on extension
fn import_decl<'i>(input: &mut &'i str) -> PResult<Import> {
    seq!(
         _: (ws, reserved(keyword::IMPORT), ws),
         // After import keyword, commit
         cut_err(delimited("\"", file_path, "\""))
            .context(StrContext::Label("import path"))
            .context(StrContext::Expected(StrContextValue::Description("quoted file path (.c or .rs)"))),
         _: cut_err((ws, reserved(keyword::AS), ws))
            .context(StrContext::Expected(StrContextValue::StringLiteral("as"))),
         cut_err(identifier)
            .context(StrContext::Label("import alias")),
         _: cut_err((ws, ';', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
    )
    .map(|(path, alias): (PathBuf, String)| {
        match path.extension().and_then(|e| e.to_str()) {
            Some("c") => Import::CFile { path, alias },
            Some("rs") => Import::RustFile { path, alias },
            _ => unreachable!("file_path parser only accepts .c and .rs"),
        }
    })
    .parse_next(input)
}

// ============================================================================
// Mapping Parser
// ============================================================================
/// Parse a mapping declaration
/// [High|Low]? 'Mapping' ID '(' memRegion (',' address)? ',' STRING (',' BOOL)? ')' ';'
fn mapping_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<MappingDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            MappingDecl {
                security_label: opt(security_label).map(Option::unwrap_or_default),
                _: (ws, reserved(keyword::MAPPING), ws),

                // After Mapping keyword, commit
                name: cut_err(identifier)
                    .context(StrContext::Label("mapping name")),
                _: cut_err((ws, '(', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('('))),
                mem_region_offset: offset_of(full_input),
                mem_region: cut_err(identifier)
                    .context(StrContext::Label("region name")),
                vaddr_offset: offset_of(full_input),
                vaddr: opt(preceded((ws, ",", ws), hex.map(Address::from))),
                _: (ws, ",", ws),
                perms: cut_err(string_literal.map(|s| Permission::from_str(s).unwrap()))
                    .context(StrContext::Label("permissions"))
                    .context(StrContext::Expected(StrContextValue::Description("permission string like \"rw\""))),
                cached: opt(preceded((ws, ",", ws), bool_literal)).map(Option::unwrap_or_default),

                _: cut_err((ws, ')', ws, ';'))
                    .context(StrContext::Expected(StrContextValue::Description("closing ')' and ';'"))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        let _ = ws.parse_next(input);
        Ok(decl)
    }
}

// ============================================================================
// Constructor Block Parser
// ============================================================================

/// Parse the field suffix of a mapping access: `.vaddr`, `.paddr`, or `.size`.
fn var_field<'i>(input: &mut &'i str) -> PResult<VarField> {
    preceded(
        ('.', ws),
        alt((
            "vaddr".value(VarField::Vaddr),
            "paddr".value(VarField::Paddr),
            "size".value(VarField::Size),
        )),
    )
    .parse_next(input)
}

/// Parse the RHS of a constructor assignment.
///
/// Classifies as `MappingField` only when the RHS is exactly `name.field`
/// with nothing between the field and the terminating `;`. Any expression
/// that continues beyond the field (e.g. `ring_buffer.vaddr + offset`) is
/// classified as `Opaque` and consumed verbatim up to `;`.
fn assign_rhs<'i>(input: &mut &'i str) -> PResult<AssignRhs> {
    use winnow::combinator::{peek, terminated as term};
    alt((
        // MappingField only if followed immediately by optional ws then ';'
        term(
            seq!(AssignRhs::MappingField {
                mapping: identifier,
                field: var_field,
            }),
            (ws, peek(';')),
        ),
        // Opaque: consume until ';' (exclusive), ignore the content.
        token::take_till(0.., |c| c == ';').value(AssignRhs::Opaque),
    ))
    .parse_next(input)
}

/// Parse one assignment statement: `var = rhs ;`
fn constructor_assign<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ConstructorAssign> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let (var, _, rhs) = (
            identifier,
            (ws, '=', ws),
            cut_err(assign_rhs).context(StrContext::Label("assignment right-hand side")),
        )
            .parse_next(input)?;
        cut_err((ws, ';'))
            .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
            .parse_next(input)?;
        let end = full_input.len() - input.len();
        Ok(ConstructorAssign {
            var,
            rhs,
            span: start..end,
        })
    }
}

/// Parse the full `(): { assign* }` constructor block.
fn constructor_block<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<Vec<ConstructorAssign>> + 'i {
    move |input: &mut &'i str| {
        let _ = (ws, "()", ws, ':', ws, '{', ws).parse_next(input)?;
        let assigns: Vec<ConstructorAssign> =
            repeat(0.., delimited(ws, constructor_assign(full_input), ws)).parse_next(input)?;
        cut_err('}')
            .context(StrContext::Expected(StrContextValue::CharLiteral('}')))
            .parse_next(input)?;
        Ok(assigns)
    }
}

// ============================================================================
// Program Item Parser
// ============================================================================

/// A program item that can appear at the top level.
enum ProgramItem {
    Import(Import),
    Mapping(MappingDecl),
    Constructor(Vec<ConstructorAssign>),
    Gvar(VarDecl),
    Event(CompEventDecl),
    Process(ProcessDecl),
}

/// Parse a single program item.
fn program_item<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ProgramItem> + 'i {
    move |input: &mut &'i str| {
        delimited(
            ws,
            alt((
                import_decl.map(ProgramItem::Import),
                mapping_decl(full_input).map(ProgramItem::Mapping),
                var_decl(full_input).map(ProgramItem::Gvar),
                constructor_block(full_input).map(ProgramItem::Constructor),
                parse_event_decl(full_input).map(ProgramItem::Event),
                parse_process(full_input).map(ProgramItem::Process),
            ))
            .context(StrContext::Label("program item")),
            ws,
        )
        .parse_next(input)
    }
}

// ============================================================================
// Top-level Parser
// ============================================================================

/// Parse an entire program (`.fi` file) without error recovery.
pub fn program<'i>(input: &mut &'i str) -> PResult<Program> {
    let full_input: &str = input;
    terminated(repeat(0.., program_item(full_input)), eof)
        .map(|items: Vec<ProgramItem>| {
            let mut imports = Vec::new();
            let mut mappings = Vec::new();
            let mut constructor = Vec::new();
            let mut vars = Vec::new();
            let mut events = Vec::new();
            let mut processes = Vec::new();
            for item in items {
                match item {
                    ProgramItem::Import(i) => imports.push(i),
                    ProgramItem::Mapping(m) => mappings.push(m),
                    ProgramItem::Constructor(assigns) => constructor.extend(assigns),
                    ProgramItem::Gvar(v) => vars.push(v),
                    ProgramItem::Event(decl) => events.push(decl),
                    ProgramItem::Process(decl) => processes.push(decl),
                }
            }
            Program {
                imports,
                mappings,
                vars,
                constructor,
                events,
                processes,
                filename: String::new(),
            }
        })
        .parse_next(input)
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
    let mut remaining: &str = input;
    let mut imports = Vec::new();
    let mut mappings = Vec::new();
    let mut constructor = Vec::new();
    let mut vars = Vec::new();
    let mut events = Vec::new();
    let mut processes = Vec::new();
    let mut errors = Vec::new();
    let mut seen_proc = false;

    let _ = ws(&mut remaining);

    while !remaining.is_empty() {
        let checkpoint = remaining;
        match program_item(input).parse_next(&mut remaining) {
            Ok(item) => match item {
                ProgramItem::Import(i) => imports.push(i),
                ProgramItem::Mapping(m) => mappings.push(m),
                ProgramItem::Constructor(assigns) => constructor.extend(assigns),
                ProgramItem::Gvar(v) => vars.push(v),
                ProgramItem::Event(decl) => {
                    if seen_proc {
                        let offset = input.len() - remaining.len();
                        errors.push(Diagnostic::new(
                            format!(
                                "evt `{}` declared after a proc — all evt declarations must precede proc definitions",
                                decl.name
                            ),
                            offset.saturating_sub(decl.name.len() + 4)..offset,
                            input.to_owned(),
                        ));
                    }
                    events.push(decl);
                }
                ProgramItem::Process(decl) => {
                    seen_proc = true;
                    processes.push(decl);
                }
            },
            Err(err) => {
                let ctx_err = err.into_inner().expect("complete input");

                let error_byte = input.len() - remaining.len();
                let start_byte = input.len() - checkpoint.len();
                let span_start = error_byte.max(start_byte);
                let span_end = (span_start + 1).min(input.len());

                errors.push(Diagnostic::new(
                    ctx_err.to_string(),
                    span_start..span_end,
                    input.to_owned(),
                ));

                remaining = checkpoint;
                match remaining.find(';') {
                    Some(pos) => remaining = &remaining[pos + 1..],
                    None => break,
                }
            }
        }
        let _ = ws(&mut remaining);
    }

    if !remaining.is_empty() && errors.is_empty() {
        let offset = input.len() - remaining.len();
        errors.push(Diagnostic::new(
            "unexpected content after program items".to_string(),
            offset..offset + 1,
            input.to_owned(),
        ));
    }

    if errors.is_empty() {
        Ok(Program {
            imports,
            mappings,
            vars,
            constructor,
            events,
            processes,
            filename: String::new(),
        })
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

    #[test]
    fn test_parse_import_c_file() {
        let input = r#"import "eth.c" as eth;"#;
        let mut input = input;
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::CFile { path, alias } => {
                assert_eq!(path.to_str(), Some("eth.c"));
                assert_eq!(alias, "eth");
            }
            _ => panic!("Expected CFile import"),
        }
    }

    #[test]
    fn test_parse_import_rust_file() {
        let input = r#"import "driver.rs" as driver;"#;
        let mut input = input;
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::RustFile { path, alias } => {
                assert_eq!(path.to_str(), Some("driver.rs"));
                assert_eq!(alias, "driver");
            }
            _ => panic!("Expected RustFile import"),
        }
    }

    #[test]
    fn test_parse_mapping_with_cached() {
        let input = r#"Mapping ring_buffer(ring_buffer_outer, "rw", false);"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
        assert_eq!(result.name, "ring_buffer");
        assert_eq!(result.mem_region, "ring_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert!(!result.cached);
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mapping_without_cached() {
        let input = r#"Mapping packet_buffer(packet_buffer_outer, "rw");"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
        assert_eq!(result.name, "packet_buffer");
        assert_eq!(result.mem_region, "packet_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert!(!result.cached);
    }

    #[test]
    fn test_parse_mapping_with_security_label() {
        let input = r#"High Mapping secret_buffer(secret_region, "r");"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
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
            Import::CFile { path, alias } => {
                assert_eq!(path, "eth.c");
                assert_eq!(alias, "eth");
            }
            _ => panic!("Expected CFile import"),
        }
        match &result.imports[2] {
            Import::CFile { path, alias } => {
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
            let mut remaining = *input;
            let result = mapping_decl(input)(&mut remaining).unwrap();
            assert_eq!(result.perms, *expected, "failed for: {input}");
        }
    }

    #[test]
    fn test_parse_mapping_cached_true() {
        let input = r#"Mapping buffer(region, "rw", true);"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
        assert!(result.cached);
    }

    #[test]
    fn test_parse_low_security_label() {
        let input = r#"Low Mapping buffer(region, "rw");"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mixed_security_labels() {
        let input = r#"
High Mapping secret(high_region, "rw");
Low Mapping public(low_region, "r");
Mapping default(other_region, "rw");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.mappings.len(), 3);
        assert_eq!(result.mappings[0].security_label, SecurityLabel::High);
        assert_eq!(result.mappings[0].name, "secret");
        assert_eq!(result.mappings[1].security_label, SecurityLabel::Low);
        assert_eq!(result.mappings[1].name, "public");
        assert_eq!(result.mappings[2].security_label, SecurityLabel::Low); // default
        assert_eq!(result.mappings[2].name, "default");
    }

    #[test]
    fn test_parse_constructor_mapping_fields() {
        let input = r#"
Mapping ring_buffer(mr1, 0x1000, "rw");
(): {
    rbd = ring_buffer.vaddr;
    sz  = ring_buffer.size;
    pa  = ring_buffer.paddr;
}
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.constructor.len(), 3);
        assert_eq!(result.constructor[0].var, "rbd");
        assert!(matches!(
            &result.constructor[0].rhs,
            AssignRhs::MappingField { mapping, field: VarField::Vaddr }
            if mapping == "ring_buffer"
        ));
        assert!(matches!(
            &result.constructor[1].rhs,
            AssignRhs::MappingField {
                field: VarField::Size,
                ..
            }
        ));
        assert!(matches!(
            &result.constructor[2].rhs,
            AssignRhs::MappingField {
                field: VarField::Paddr,
                ..
            }
        ));
    }

    #[test]
    fn test_parse_constructor_opaque_rhs() {
        let input = r#"
Mapping ring_buffer(mr1, 0x1000, "rw");
(): {
    tbd = ring_buffer.vaddr + (sizeof(struct rbd) * RBD_COUNT);
}
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.constructor.len(), 1);
        assert!(matches!(&result.constructor[0].rhs, AssignRhs::Opaque));
    }

    #[test]
    fn test_parse_constructor_empty_block() {
        let input = r#"(): {}"#;
        let result = parse(input).unwrap();
        assert_eq!(result.constructor.len(), 0);
    }

    #[test]
    fn test_parse_constructor_with_comments() {
        let input = r#"
(): {
    eth = eth_reg.vaddr; // interrupt register
    rbd = buf.vaddr;     /* receive descriptor */
}
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.constructor.len(), 2);
        assert_eq!(result.constructor[0].var, "eth");
        assert_eq!(result.constructor[1].var, "rbd");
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
        let input = r#"
evt handle_irq: eth.handle_irq();
evt reset_buffer.|idx: int|: eth.reset();
evt send_frame.|pkt: int|: eth.send_frame();
"#;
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
        let input = r#"
proc Notified()      { irq?159 -> Handle_eth(); Notified(); }
proc Handle_eth()    { handle_irq -> Skip; }
proc Reply(pkt: int) { o2d!pkt -> Skip; }
"#;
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
    fn test_parse_evt_after_proc_rejected() {
        let input = r#"
proc Foo() { Skip; }
evt bad_order: eth.go();
"#;
        let result = parse(input);
        assert!(result.is_err(), "expected ordering error, got success");
        let errs = result.unwrap_err();
        assert!(
            errs.iter().any(|e| e.to_string().contains("proc")),
            "expected ordering diagnostic; got: {:?}",
            errs
        );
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
    fn test_parse_mapping_with_underscores() {
        let input = r#"Mapping ring_buffer_outer(memory_region_1, "rw", false);"#;
        let mut remaining = input;
        let result = mapping_decl(input)(&mut remaining).unwrap();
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
            if path.extension().map_or(false, |e| e == "fi") {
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
                        .map(|diag| diag.to_string())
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
}
