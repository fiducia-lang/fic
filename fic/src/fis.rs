//! Winnow-based parser for the Fiducia language
//!
//! This module provides a parser combinator implementation using winnow.

use winnow::combinator::{alt, delimited, opt, preceded, repeat, terminated};
use winnow::error::{ContextError, ErrMode, ModalResult};
use winnow::prelude::*;
use winnow::token::{literal, take_till, take_while};

use crate::sdf::SecurityLabel;

/// Result type alias for parser functions
type PResult<T> = ModalResult<T, ContextError>;

// ============================================================================
// AST Types
// ============================================================================

/// Parsed program - a collection of declarations
#[derive(Debug, Clone)]
pub struct Program {
    pub declarations: Vec<Declaration>,
}

/// A declaration in the program
#[derive(Debug, Clone)]
pub enum Declaration {
    MemoryRegion(MemoryRegionDecl),
    ProtectionDomain(ProtectionDomainDecl),
    Channel(ChannelDecl),
    System(SystemDecl),
}

/// Memory region declaration
#[derive(Debug, Clone)]
pub struct MemoryRegionDecl {
    pub security_label: SecurityLabel,
    pub name: String,
    pub page_count: u64,
    pub page_size: Option<u64>,
    pub phys_addr: Option<u64>,
}

/// Protection domain declaration
#[derive(Debug, Clone)]
pub struct ProtectionDomainDecl {
    pub name: String,
    pub priority: u32,
    pub budget: Option<u32>,
    pub period: Option<u32>,
}

/// Channel declaration (all types)
#[derive(Debug, Clone)]
pub struct ChannelDecl {
    pub kind: ChannelKind,
    pub name: String,
    pub pd_a: String,
    pub pd_b: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    SyncUni,  // Sync Chan a --> b
    AsyncUni, // [Async] Chan a --> b
    AsyncBi,  // [Async] Chan a <-> b
}

/// System declaration
#[derive(Debug, Clone)]
pub struct SystemDecl {
    pub pds: Vec<String>,
}

// ============================================================================
// Utility Parsers
// ============================================================================

/// Parse whitespace and comments
fn ws<'i>(input: &mut &'i str) -> PResult<()> {
    repeat(
        0..,
        alt((
            take_while(1.., |c: char| c.is_ascii_whitespace()).void(),
            line_comment.void(),
            block_comment.void(),
        )),
    )
    .parse_next(input)
}

/// Parse a line comment: // ...
fn line_comment<'i>(input: &mut &'i str) -> PResult<&'i str> {
    (literal("//"), take_till(0.., |c| c == '\n' || c == '\r'))
        .take()
        .parse_next(input)
}

/// Parse a block comment: /* ... */
fn block_comment<'i>(input: &mut &'i str) -> PResult<&'i str> {
    let start = *input;
    if !input.starts_with("/*") {
        return Err(winnow::error::ErrMode::Backtrack(ContextError::new()));
    }
    *input = &input[2..];
    if let Some(end) = input.find("*/") {
        let result = &start[..end + 4];
        *input = &input[end + 2..];
        Ok(result)
    } else {
        Err(winnow::error::ErrMode::Backtrack(ContextError::new()))
    }
}

/// Parse an identifier: [a-zA-Z_][a-zA-Z0-9_]*
fn identifier<'i>(input: &mut &'i str) -> PResult<String> {
    (
        take_while(1, |c: char| c.is_ascii_alphabetic() || c == '_'),
        take_while(0.., |c: char| c.is_ascii_alphanumeric() || c == '_'),
    )
        .take()
        .map(|s: &str| s.to_string())
        .parse_next(input)
}

/// Parse a decimal number: [0-9][0-9_]*
fn number<'i>(input: &mut &'i str) -> PResult<u64> {
    take_while(1.., |c: char| c.is_ascii_digit() || c == '_')
        .try_map(|s: &str| {
            let clean: String = s.chars().filter(|&c| c != '_').collect();
            clean.parse::<u64>()
        })
        .parse_next(input)
}

/// Parse a hex number: 0x[0-9a-fA-F_]+
fn hex_number<'i>(input: &mut &'i str) -> PResult<u64> {
    preceded(
        literal("0x"),
        take_while(1.., |c: char| c.is_ascii_hexdigit() || c == '_'),
    )
    .try_map(|s: &str| {
        let clean: String = s.chars().filter(|&c| c != '_').collect();
        u64::from_str_radix(&clean, 16)
    })
    .parse_next(input)
}

/// Parse a keyword, ensuring it's not followed by alphanumeric chars
fn keyword<'i>(kw: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| {
        let result = literal(kw).parse_next(input)?;
        // Ensure not followed by alphanumeric or underscore
        if let Some(c) = input.chars().next() {
            if c.is_ascii_alphanumeric() || c == '_' {
                return Err(ErrMode::Backtrack(ContextError::new()));
            }
        }
        Ok(result)
    }
}

/// Parse a symbol with surrounding whitespace
fn sym<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, literal(s), ws).parse_next(input)
}

/// Parse a keyword with surrounding whitespace
fn kw<'i>(s: &'static str) -> impl FnMut(&mut &'i str) -> PResult<&'i str> {
    move |input: &mut &'i str| delimited(ws, keyword(s), ws).parse_next(input)
}

// ============================================================================
// Security Label Parser
// ============================================================================

fn security_label<'i>(input: &mut &'i str) -> PResult<SecurityLabel> {
    alt((
        keyword("High").value(SecurityLabel::High),
        keyword("Low").value(SecurityLabel::Low),
    ))
    .parse_next(input)
}

// ============================================================================
// Declaration Parsers
// ============================================================================

/// Parse a memory region declaration
/// secLabel? 'MemoryRegion' ID '=' 'new' 'MemoryRegion' '(' pageCount (',' pageSize?)? (',' physAddr?)? ')' ';'
fn memory_region_decl<'i>(input: &mut &'i str) -> PResult<MemoryRegionDecl> {
    let security_label = opt(terminated(
        security_label,
        take_while(1.., |c: char| c.is_ascii_whitespace()),
    ))
    .map(|o| o.unwrap_or(SecurityLabel::Low))
    .parse_next(input)?;

    kw("MemoryRegion").parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    kw("new").parse_next(input)?;
    kw("MemoryRegion").parse_next(input)?;
    sym("(").parse_next(input)?;

    let page_count = number.parse_next(input)?;
    ws.parse_next(input)?;

    // Optional page_size
    let page_size = opt(preceded(sym(","), opt(hex_number)))
        .map(|o| o.flatten())
        .parse_next(input)?;

    // Optional phys_addr
    let phys_addr = opt(preceded(sym(","), opt(hex_number)))
        .map(|o| o.flatten())
        .parse_next(input)?;

    sym(")").parse_next(input)?;
    sym(";").parse_next(input)?;

    Ok(MemoryRegionDecl {
        security_label,
        name,
        page_count,
        page_size,
        phys_addr,
    })
}

/// Parse a protection domain declaration
/// 'ProtectionDomain' ID '=' 'new' 'ProtectionDomain' '(' priority (',' budget?)? (',' period)? ')' ';'
fn protection_domain_decl<'i>(input: &mut &'i str) -> PResult<ProtectionDomainDecl> {
    kw("ProtectionDomain").parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    kw("new").parse_next(input)?;
    kw("ProtectionDomain").parse_next(input)?;
    sym("(").parse_next(input)?;

    let priority = number.map(|n| n as u32).parse_next(input)?;
    ws.parse_next(input)?;

    // Optional budget
    let budget = opt(preceded(sym(","), opt(number.map(|n| n as u32))))
        .map(|o| o.flatten())
        .parse_next(input)?;

    // Optional period
    let period = opt(preceded(sym(","), number.map(|n| n as u32))).parse_next(input)?;

    sym(")").parse_next(input)?;
    sym(";").parse_next(input)?;

    Ok(ProtectionDomainDecl {
        name,
        priority,
        budget,
        period,
    })
}

/// Parse a sync channel declaration
/// 'Sync' 'Chan' ID '=' pdId '-->' pdId ';'?
fn sync_channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    kw("Sync").parse_next(input)?;
    kw("Chan").parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    let pd_a = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("-->").parse_next(input)?;
    let pd_b = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    opt(sym(";")).parse_next(input)?;

    Ok(ChannelDecl {
        kind: ChannelKind::SyncUni,
        name,
        pd_a,
        pd_b,
    })
}

/// Parse an async channel declaration (uni or bidirectional)
/// 'Async'? 'Chan' ID '=' pdId ('<->' | '-->') pdId ';'?
fn async_channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    opt(kw("Async")).parse_next(input)?;
    kw("Chan").parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    let pd_a = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    // Parse the channel operator - try <-> first (it's longer)
    let kind = alt((
        literal("<->").value(ChannelKind::AsyncBi),
        literal("-->").value(ChannelKind::AsyncUni),
    ))
    .parse_next(input)?;
    ws.parse_next(input)?;

    let pd_b = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    opt(sym(";")).parse_next(input)?;

    Ok(ChannelDecl {
        kind,
        name,
        pd_a,
        pd_b,
    })
}

/// Parse any channel declaration
fn channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    alt((sync_channel_decl, async_channel_decl)).parse_next(input)
}

/// Parse a system declaration
/// 'System' '=' pdId ('|||' pdId)* ';'
fn system_decl<'i>(input: &mut &'i str) -> PResult<SystemDecl> {
    kw("System").parse_next(input)?;
    sym("=").parse_next(input)?;

    let first_pd = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    let rest_pds: Vec<String> = repeat(0.., preceded(sym("|||"), identifier)).parse_next(input)?;

    sym(";").parse_next(input)?;

    let mut pds = vec![first_pd];
    pds.extend(rest_pds);

    Ok(SystemDecl { pds })
}

/// Parse a single declaration
fn declaration<'i>(input: &mut &'i str) -> PResult<Declaration> {
    ws.parse_next(input)?;
    alt((
        memory_region_decl.map(Declaration::MemoryRegion),
        protection_domain_decl.map(Declaration::ProtectionDomain),
        channel_decl.map(Declaration::Channel),
        system_decl.map(Declaration::System),
    ))
    .parse_next(input)
}

/// Parse an entire program
pub fn program<'i>(input: &mut &'i str) -> PResult<Program> {
    let declarations: Vec<Declaration> = repeat(0.., declaration).parse_next(input)?;
    ws.parse_next(input)?;

    // Ensure we consumed all input
    if !input.is_empty() {
        return Err(winnow::error::ErrMode::Backtrack(ContextError::new()));
    }

    Ok(Program { declarations })
}

/// Main parsing function
pub fn parse(input: &str) -> Result<Program, String> {
    let mut input = input;
    program
        .parse_next(&mut input)
        .map_err(|e| format!("Parse error: {:?}", e))
}
