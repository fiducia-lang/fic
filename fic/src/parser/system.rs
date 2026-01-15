//! Parser for Fiducia System Description (.fis) files
//!
//! This module implements the grammar rules for parsing .fis files,
//! which define system-level declarations like memory regions,
//! protection domains, channels, and system composition.

use winnow::combinator::{alt, opt, preceded, repeat, terminated};
use winnow::prelude::*;
use serde::{Deserialize, Serialize};

use super::datatypes::Address;
use super::infoflow::SecurityLabel;

use super::ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, System, ProtectionDomainDecl,
    SystemDecl,
};
use super::lexer::{
    hex_number, identifier, kw, number, sym, ws, PResult,
    keyword, symbol,
};

use super::infoflow::security_label;

/// Page sizes supported by seL4
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageSize {
    Small = 0x1000,   // 4KiB
    Large = 0x200000, // 2MiB
}

impl PageSize {
    pub fn from_hex(value: u64) -> Result<Self, String> {
        match value {
            0x1000 => Ok(PageSize::Small),
            0x200000 => Ok(PageSize::Large),
            _ => Err(format!("Invalid page size: {:#x}", value)),
        }
    }

    pub fn value(&self) -> u64 {
        *self as u64
    }
}

impl Default for PageSize {
    fn default() -> Self {
        PageSize::Small
    }
}


/// Memory access permissions
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    R,
    RW,
    RX,
    RWX,
    X,
    WX,
}

impl Permission {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.to_lowercase().as_str() {
            "r" => Ok(Permission::R),
            "rw" => Ok(Permission::RW),
            "rx" => Ok(Permission::RX),
            "rwx" => Ok(Permission::RWX),
            "x" => Ok(Permission::X),
            "wx" => Ok(Permission::WX),
            _ => Err(format!("Invalid permission: {}", s)),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::R => "r",
            Permission::RW => "rw",
            Permission::RX => "rx",
            Permission::RWX => "rwx",
            Permission::X => "x",
            Permission::WX => "wx",
        }
    }
}

// ============================================================================
// Declaration Parsers
// ============================================================================
/// Parse a memory region declaration
/// secLabel? 'MemoryRegion' ID '(' (pageSize ',')? size (',' physAddr)? ')' ';'
fn memory_region_decl<'i>(input: &mut &'i str) -> PResult<MemoryRegionDecl> {
    let sec_label = opt(security_label)
        .map(|o| o.unwrap_or(SecurityLabel::Low))
        .parse_next(input)?;

    kw(keyword::MEMORY_REGION).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::LPAREN).parse_next(input)?;

    // Optional page_size followed by comma, converted to PageSize enum
    let page_size = opt(terminated(hex_number, sym(symbol::COMMA)))
        .map(|o| o.and_then(|n| PageSize::from_hex(n).ok()))
        .parse_next(input)?;

    // Size (required), converted to Address
    let size = hex_number.map(Address::from).parse_next(input)?;
    ws.parse_next(input)?;

    // Optional phys_addr, converted to Address
    let phys_addr = opt(preceded(sym(symbol::COMMA), hex_number))
        .map(|o| o.map(Address::from))
        .parse_next(input)?;

    sym(symbol::RPAREN).parse_next(input)?;
    sym(symbol::SEMICOLON).parse_next(input)?;

    Ok(MemoryRegionDecl {
        security_label: sec_label,
        name,
        page_size,
        size,
        phys_addr,
    })
}

/// Parse a protection domain declaration
/// 'ProtectionDomain' ID '(' priority (',' irq (',' budget (',' period)?)?)? ')' ';'
fn protection_domain_decl<'i>(input: &mut &'i str) -> PResult<ProtectionDomainDecl> {
    kw(keyword::PROTECTION_DOMAIN).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::LPAREN).parse_next(input)?;
    let priority = number.map(|n| n as u8).parse_next(input)?;
    ws.parse_next(input)?;

    // Optional irq (default 0 = no IRQ)
    let irq = opt(preceded(sym(symbol::COMMA), number.map(|n| n as u8)))
        .map(|o| o.unwrap_or(0))
        .parse_next(input)?;

    // Optional budget
    let budget = opt(preceded(sym(symbol::COMMA), number.map(|n| n as u32))).parse_next(input)?;

    // Optional period
    let period = opt(preceded(sym(symbol::COMMA), number.map(|n| n as u32))).parse_next(input)?;

    sym(symbol::RPAREN).parse_next(input)?;
    sym(symbol::SEMICOLON).parse_next(input)?;

    Ok(ProtectionDomainDecl {
        name,
        priority,
        irq,
        budget,
        period,
    })
}

/// Parse a sync channel declaration
/// 'Sync' 'Chan' ID '=' pdId '-->' pdId ';'?
fn sync_channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    kw(keyword::SYNC).parse_next(input)?;
    kw(keyword::CHAN).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::ASSIGN).parse_next(input)?;
    let pd_a = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::CHANNEL_UNI).parse_next(input)?;
    let pd_b = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    opt(sym(symbol::SEMICOLON)).parse_next(input)?;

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
    opt(kw(keyword::ASYNC)).parse_next(input)?;
    kw(keyword::CHAN).parse_next(input)?;
    let name = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    sym(symbol::ASSIGN).parse_next(input)?;
    let pd_a = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    // Parse the channel operator - try <-> first (it's longer)
    let kind = alt((
        sym(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
        sym(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
    ))
    .parse_next(input)?;
    ws.parse_next(input)?;

    let pd_b = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    opt(sym(symbol::SEMICOLON)).parse_next(input)?;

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
    kw(keyword::SYSTEM).parse_next(input)?;
    sym(symbol::ASSIGN).parse_next(input)?;

    let first_pd = identifier.parse_next(input)?;
    ws.parse_next(input)?;

    let rest_pds: Vec<String> = repeat(0.., preceded(sym(symbol::INTERLEAVE), identifier)).parse_next(input)?;

    sym(symbol::SEMICOLON).parse_next(input)?;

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

/// Parse an entire system specification
pub fn system<'i>(input: &mut &'i str) -> PResult<System> {
    let declarations: Vec<Declaration> = repeat(0.., declaration).parse_next(input)?;
    ws.parse_next(input)?;

    // Ensure we consumed all input
    if !input.is_empty() {
        return Err(winnow::error::ErrMode::Backtrack(
            winnow::error::ContextError::new(),
        ));
    }

    Ok(System { declarations })
}

/// Main parsing function for .fis files
pub fn parse(input: &str) -> Result<System, String> {
    let mut input = input;
    system
        .parse_next(&mut input)
        .map_err(|e| format!("Parse error: {:?}", e))
}
