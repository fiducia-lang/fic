//! Parser for Fiducia System Description (.fis) files
//!
//! This module implements the grammar rules for parsing .fis files,
//! which define system-level declarations like memory regions,
//! protection domains, channels, and system composition.

use winnow::combinator::{alt, opt, preceded, repeat, terminated};
use winnow::prelude::*;
use winnow::token::take_while;

use crate::sdf::SecurityLabel;

use super::ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, Program, ProtectionDomainDecl,
    SystemDecl,
};
use super::lexer::{
    hex_number, identifier, keywords, kw, number, security_label, sym, ws, PResult,
};

// ============================================================================
// Declaration Parsers
// ============================================================================

/// Parse a memory region declaration
/// secLabel? 'MemoryRegion' ID '=' 'new' 'MemoryRegion' '(' pageCount (',' pageSize?)? (',' physAddr?)? ')' ';'
fn memory_region_decl<'i>(input: &mut &'i str) -> PResult<MemoryRegionDecl> {
    let sec_label = opt(terminated(
        security_label,
        take_while(1.., |c: char| c.is_ascii_whitespace()),
    ))
    .map(|o| o.unwrap_or(SecurityLabel::Low))
    .parse_next(input)?;

    kw(keywords::MEMORY_REGION).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    kw(keywords::NEW).parse_next(input)?;
    kw(keywords::MEMORY_REGION).parse_next(input)?;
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
        security_label: sec_label,
        name,
        page_count,
        page_size,
        phys_addr,
    })
}

/// Parse a protection domain declaration
/// 'ProtectionDomain' ID '=' 'new' 'ProtectionDomain' '(' priority (',' budget?)? (',' period)? ')' ';'
fn protection_domain_decl<'i>(input: &mut &'i str) -> PResult<ProtectionDomainDecl> {
    kw(keywords::PROTECTION_DOMAIN).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym("=").parse_next(input)?;
    kw(keywords::NEW).parse_next(input)?;
    kw(keywords::PROTECTION_DOMAIN).parse_next(input)?;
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
    kw(keywords::SYNC).parse_next(input)?;
    kw(keywords::CHAN).parse_next(input)?;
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
    use winnow::token::literal;

    opt(kw(keywords::ASYNC)).parse_next(input)?;
    kw(keywords::CHAN).parse_next(input)?;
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
    kw(keywords::SYSTEM).parse_next(input)?;
    sym("=").parse_next(input)?;

    let first_pd = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    let rest_pds: Vec<String> = repeat(0.., preceded(sym("|||"), identifier)).parse_next(input)?;

    sym(";").parse_next(input)?;

    let mut pds = vec![first_pd];
    pds.extend(rest_pds);

    Ok(SystemDecl { pds })
}

// ============================================================================
// Top-level Parsers
// ============================================================================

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

/// Parse an entire FIS program
pub fn program<'i>(input: &mut &'i str) -> PResult<Program> {
    let declarations: Vec<Declaration> = repeat(0.., declaration).parse_next(input)?;
    ws.parse_next(input)?;

    // Ensure we consumed all input
    if !input.is_empty() {
        return Err(winnow::error::ErrMode::Backtrack(
            winnow::error::ContextError::new(),
        ));
    }

    Ok(Program { declarations })
}

/// Main parsing function for .fis files
pub fn parse(input: &str) -> Result<Program, String> {
    let mut input = input;
    program
        .parse_next(&mut input)
        .map_err(|e| format!("Parse error: {:?}", e))
}
