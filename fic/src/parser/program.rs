//! Parser for Fiducia Program Implementation (.fi) files
//!
//! This module implements the grammar rules for parsing .fi files,
//! which define protection domain implementations including imports,
//! memory mappings, IRQs, events, and process definitions.

use winnow::combinator::{alt, opt, preceded, repeat, terminated};
use winnow::prelude::*;
use winnow::token::{literal, take_while};

use super::ast::{Import, IrqDecl, MappingDecl, Program};
use super::infoflow::SecurityLabel;
use super::lexer::{
    hex_number, identifier, keyword, kw, number, security_label, string_literal, sym, ws, PResult,
};
use super::lexer::{keyword as kwd, symbol};

// ============================================================================
// Import Parsers
// ============================================================================

/// Parse a C file import with alias
/// 'import' STRING 'as' ID
fn import_c_file<'i>(input: &mut &'i str) -> PResult<Import> {
    kw(kwd::IMPORT).parse_next(input)?;
    let path = string_literal.parse_next(input)?;
    ws.parse_next(input)?;
    kw(kwd::AS).parse_next(input)?;
    let alias = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    Ok(Import::CFile { path, alias })
}

/// Parse a FIS file import (no alias)
/// 'import' STRING (ending with .fis)
fn import_fis_file<'i>(input: &mut &'i str) -> PResult<Import> {
    kw(kwd::IMPORT).parse_next(input)?;
    let path = string_literal.parse_next(input)?;
    ws.parse_next(input)?;

    // Verify it's a .fis file
    if !path.ends_with(".fis") {
        return Err(winnow::error::ErrMode::Backtrack(
            winnow::error::ContextError::new(),
        ));
    }

    Ok(Import::FisFile { path })
}

/// Parse any import declaration
fn import_decl<'i>(input: &mut &'i str) -> PResult<Import> {
    // Try FIS file first (more specific - requires .fis extension)
    // then C file (requires 'as' keyword)
    alt((import_fis_file, import_c_file)).parse_next(input)
}

// ============================================================================
// Mapping Parser
// ============================================================================

/// Parse a boolean literal (true/false)
fn bool_literal<'i>(input: &mut &'i str) -> PResult<bool> {
    alt((
        keyword(kwd::TRUE).value(true),
        keyword(kwd::FALSE).value(false),
    ))
    .parse_next(input)
}

/// Parse a mapping declaration
/// [High|Low]? 'Mapping' ID '(' '&' memRegionRef ',' STRING (',' BOOL)? ')' ';'
fn mapping_decl<'i>(input: &mut &'i str) -> PResult<MappingDecl> {
    // Optional security label
    let sec_label = opt(terminated(
        security_label,
        take_while(1.., |c: char| c.is_ascii_whitespace()),
    ))
    .map(|o| o.unwrap_or(SecurityLabel::Low))
    .parse_next(input)?;

    kw(kwd::MAPPING).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::LPAREN).parse_next(input)?;

    // Parse &mem_region_ref
    sym(symbol::ADDRESS_OF).parse_next(input)?;
    let mem_region_ref = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::COMMA).parse_next(input)?;

    // Parse permissions string
    let perms = string_literal.parse_next(input)?;
    ws.parse_next(input)?;

    // Optional cached parameter
    let cached = opt(preceded(sym(symbol::COMMA), bool_literal)).parse_next(input)?;

    sym(symbol::RPAREN).parse_next(input)?;
    sym(symbol::SEMICOLON).parse_next(input)?;

    Ok(MappingDecl {
        security_label: sec_label,
        name,
        mem_region_ref,
        perms,
        cached,
    })
}

// ============================================================================
// IRQ Parser
// ============================================================================

/// Parse an IRQ declaration
/// 'irq' '(' NUMBER ')' ';'
fn irq_decl<'i>(input: &mut &'i str) -> PResult<IrqDecl> {
    kw(kwd::IRQ).parse_next(input)?;
    sym(symbol::LPAREN).parse_next(input)?;
    let num = number.parse_next(input)?;
    ws.parse_next(input)?;
    sym(symbol::RPAREN).parse_next(input)?;
    sym(symbol::SEMICOLON).parse_next(input)?;

    Ok(IrqDecl { number: num })
}

// ============================================================================
// Program Item Parser
// ============================================================================

/// A program item that can appear at the top level
enum ProgramItem {
    Import(Import),
    Mapping(MappingDecl),
    Irq(IrqDecl),
}

/// Parse a single program item
fn program_item<'i>(input: &mut &'i str) -> PResult<ProgramItem> {
    ws.parse_next(input)?;
    alt((
        import_decl.map(ProgramItem::Import),
        mapping_decl.map(ProgramItem::Mapping),
        irq_decl.map(ProgramItem::Irq),
    ))
    .parse_next(input)
}

// ============================================================================
// Top-level Parser
// ============================================================================

/// Parse an entire program (.fi file)
pub fn program<'i>(input: &mut &'i str) -> PResult<Program> {
    let items: Vec<ProgramItem> = repeat(0.., program_item).parse_next(input)?;
    ws.parse_next(input)?;

    let mut imports = Vec::new();
    let mut mappings = Vec::new();
    let mut irqs = Vec::new();

    for item in items {
        match item {
            ProgramItem::Import(i) => imports.push(i),
            ProgramItem::Mapping(m) => mappings.push(m),
            ProgramItem::Irq(irq) => irqs.push(irq),
        }
    }

    Ok(Program {
        imports,
        mappings,
        irqs,
        extern_vars: Vec::new(), // Not implemented yet
    })
}

/// Main parsing function for .fi files
pub fn parse(input: &str) -> Result<Program, String> {
    let mut input = input;
    program
        .parse_next(&mut input)
        .map_err(|e| format!("Parse error: {:?}", e))
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_import_c_file() {
        let input = r#"import "eth.c" as eth"#;
        let mut input = input;
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::CFile { path, alias } => {
                assert_eq!(path, "eth.c");
                assert_eq!(alias, "eth");
            }
            _ => panic!("Expected CFile import"),
        }
    }

    #[test]
    fn test_parse_import_fis_file() {
        let input = r#"import "datadiode.fis""#;
        let mut input = input;
        let result = import_decl(&mut input).unwrap();
        match result {
            Import::FisFile { path } => {
                assert_eq!(path, "datadiode.fis");
            }
            _ => panic!("Expected FisFile import"),
        }
    }

    #[test]
    fn test_parse_mapping_with_cached() {
        let input = r#"Mapping ring_buffer(&ring_buffer_outer, "rw", false);"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "ring_buffer");
        assert_eq!(result.mem_region_ref, "ring_buffer_outer");
        assert_eq!(result.perms, "rw");
        assert_eq!(result.cached, Some(false));
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mapping_without_cached() {
        let input = r#"Mapping packet_buffer(&packet_buffer_outer, "rw");"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "packet_buffer");
        assert_eq!(result.mem_region_ref, "packet_buffer_outer");
        assert_eq!(result.perms, "rw");
        assert_eq!(result.cached, None);
    }

    #[test]
    fn test_parse_mapping_with_security_label() {
        let input = r#"High Mapping secret_buffer(&secret_region, "r");"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "secret_buffer");
        assert_eq!(result.security_label, SecurityLabel::High);
    }

    #[test]
    fn test_parse_irq() {
        let input = "irq(159);";
        let mut input = input;
        let result = irq_decl(&mut input).unwrap();
        assert_eq!(result.number, 159);
    }

    #[test]
    fn test_parse_program() {
        let input = r#"
import "eth.c" as eth
import "datadiode.fis"

Mapping ring_buffer(&ring_buffer_outer, "rw", false);
Mapping packet_buffer(&packet_buffer_outer, "rw");

irq(159);
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 2);
        assert_eq!(result.mappings.len(), 2);
        assert_eq!(result.irqs.len(), 1);
    }
}
