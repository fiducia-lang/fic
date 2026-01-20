//! Parser for Fiducia Program Implementation (.fi) files
//!
//! This module implements the grammar rules for parsing .fi files,
//! which define protection domain implementations including imports,
//! memory mappings, events, and process definitions.

use winnow::combinator::{alt, cut_err, delimited, opt, preceded, repeat, terminated};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use super::ast::{Import, MappingDecl, Program};
use super::datatypes::{Permission};
use super::infoflow::{security_label};
use super::lexer::{identifier, kw, address, string_literal, sym, ws, bool_literal, PResult};
use super::lexer::{keyword, symbol};

// ============================================================================
// Import Parsers
// ============================================================================

/// Parse a C file import with alias
/// 'import' STRING 'as' ID
fn import_c_file<'i>(input: &mut &'i str) -> PResult<Import> {
    kw(keyword::IMPORT).parse_next(input)?;
    let path = string_literal.parse_next(input)?;
    ws.parse_next(input)?;
    kw(keyword::AS).parse_next(input)?;
    let alias = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    Ok(Import::CFile { path, alias })
}

/// Parse a FIS file import (no alias)
/// 'import' STRING (ending with .fis)
fn import_fis_file<'i>(input: &mut &'i str) -> PResult<Import> {
    kw(keyword::IMPORT).parse_next(input)?;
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
/// Parse a mapping declaration
/// [High|Low]? 'Mapping' ID '(' memRegion ',' STRING (',' BOOL)? ')' ';'
pub fn mapping_decl<'i>(input: &mut &'i str) -> PResult<MappingDecl> {
    (
        // 1. Optional Security Label (Defaults to Low)
        // preceded by 'ws' allows leading comments/newlines in the file
        preceded(ws, opt(terminated(security_label, ws)))
            .map(|o| o.unwrap_or_default()),

        // 2. Keyword "Mapping" -> Identifier (the name of the mapping)
        preceded((kw(keyword::MAPPING), ws), identifier),

        // 3. The Argument Block in Parentheses
        delimited(
            (sym(symbol::LPAREN), ws),
            (
                // Region Name
                identifier.context(StrContext::Label("region name")),
                
                // Optional Address
                opt(preceded((ws, sym(symbol::COMMA), ws), address)),
                
                // Permissions String
                preceded((ws, sym(symbol::COMMA), ws), string_literal),
                
                // Optional Boolean (Cached)
                opt(preceded((ws, sym(symbol::COMMA), ws), bool_literal)),
            ),
            (ws, sym(symbol::RPAREN))
        ).context(StrContext::Label("mapping arguments")),

        // 4. Required Semicolon
        preceded(ws, cut_err(sym(symbol::SEMICOLON)))
            .context(StrContext::Expected(StrContextValue::CharLiteral(';')))
    )
    .map(|(sec_label, name, (region, addr, perms_str, cache), _semi)| {
        MappingDecl {
            security_label: sec_label,
            name: name.to_string(),
            mem_region: region.to_string(),
            vaddr: addr,
            perms: Permission::from_str(&perms_str).unwrap(),
            cached: cache.unwrap_or_default(),
        }
    })
    .parse_next(input)
}

// ============================================================================
// Program Item Parser
// ============================================================================

/// A program item that can appear at the top level
enum ProgramItem {
    Import(Import),
    Mapping(MappingDecl),
}

/// Parse a single program item
fn program_item<'i>(input: &mut &'i str) -> PResult<ProgramItem> {
    ws.parse_next(input)?;
    alt((
        import_decl.map(ProgramItem::Import),
        mapping_decl.map(ProgramItem::Mapping),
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

    for item in items {
        match item {
            ProgramItem::Import(i) => imports.push(i),
            ProgramItem::Mapping(m) => mappings.push(m),
        }
    }

    Ok(Program {
        imports,
        mappings,
        vars: Vec::new(), // TODO: implement variable declarations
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
    use crate::parser::SecurityLabel;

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
        let input = r#"Mapping ring_buffer(ring_buffer_outer, "rw", false);"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "ring_buffer");
        assert_eq!(result.mem_region, "ring_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert_eq!(result.cached, false);
        assert_eq!(result.security_label, SecurityLabel::Low);
    }

    #[test]
    fn test_parse_mapping_without_cached() {
        let input = r#"Mapping packet_buffer(packet_buffer_outer, "rw");"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "packet_buffer");
        assert_eq!(result.mem_region, "packet_buffer_outer");
        assert_eq!(result.perms, Permission::RW);
        assert_eq!(result.cached, false);
    }

    #[test]
    fn test_parse_mapping_with_security_label() {
        let input = r#"High Mapping secret_buffer(secret_region, "r");"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "secret_buffer");
        assert_eq!(result.security_label, SecurityLabel::High);
    }

    #[test]
    fn test_parse_program() {
        let input = r#"
import "eth.c" as eth
import "datadiode.fis"

Mapping ring_buffer(ring_buffer_outer, "rw", false);
Mapping packet_buffer(packet_buffer_outer, "rw");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 2);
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
import "eth.c" as eth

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
import "eth.c" as eth
import "uart.c" as uart
import "gpio.c" as gpio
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
        // Test different permission strings
        let inputs = [
            r#"Mapping m1(region, "r");"#,
            r#"Mapping m2(region, "rw");"#,
            r#"Mapping m3(region, "rx");"#,
            r#"Mapping m4(region, "rwx");"#,
        ];
        let expected_perms = [Permission::R, Permission::RW, Permission::RX, Permission::RWX];

        for (input, expected) in inputs.iter().zip(expected_perms.iter()) {
            let mut inp = *input;
            let result = mapping_decl(&mut inp).unwrap();
            assert_eq!(result.perms, *expected);
        }
    }

    #[test]
    fn test_parse_mapping_cached_true() {
        let input = r#"Mapping buffer(region, "rw", true);"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.cached, true);
    }

    #[test]
    fn test_parse_low_security_label() {
        let input = r#"Low Mapping buffer(region, "rw");"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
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
    fn test_parse_imports_and_mappings_interleaved() {
        // Imports and mappings can be in any order
        let input = r#"
import "datadiode.fis"
Mapping m1(r1, "rw");
import "eth.c" as eth
Mapping m2(r2, "r");
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.imports.len(), 2);
        assert_eq!(result.mappings.len(), 2);
    }

    #[test]
    fn test_parse_mapping_with_underscores() {
        let input = r#"Mapping ring_buffer_outer(memory_region_1, "rw", false);"#;
        let mut input = input;
        let result = mapping_decl(&mut input).unwrap();
        assert_eq!(result.name, "ring_buffer_outer");
        assert_eq!(result.mem_region, "memory_region_1");
    }
}
