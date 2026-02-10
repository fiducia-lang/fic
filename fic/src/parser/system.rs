//! Parser for Fiducia System Description (.fis) files
//!
//! This module implements the grammar rules for parsing .fis files,
//! which define system-level declarations like memory regions,
//! protection domains, channels, and system composition.

use winnow::ascii::{digit1};
use winnow::combinator::{alt, delimited, opt, preceded, repeat, separated};
use winnow::prelude::*;
use winnow::combinator::{seq, eof, terminated};

use super::datatypes::{Address, PageSize};
use super::infoflow::SecurityLabel;
//caruse super::error::ParseError;

use super::ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, System, ProtectionDomainDecl,
    SystemDecl,
};
use super::lexer::{
    address, identifier, kw, sym, ws, PResult,
    keyword, symbol,
};

use super::infoflow::security_label;

// ============================================================================
// Declaration Parsers
// ============================================================================
/// Parse a memory region declaration
/// secLabel? 'MemoryRegion' ID '(' size (',' pageSize)? (',' physAddr)? ')' ';'
fn memory_region_decl<'i>(input: &mut &'i str) -> PResult<MemoryRegionDecl> {
    seq!{ 
        MemoryRegionDecl {
            security_label: opt(security_label).map(|o| o.unwrap_or(SecurityLabel::Low)),
            
            _: (ws, kw(keyword::MEMORY_REGION), ws),
            
            name: identifier,
            _: (ws, '(', ws),

            size: address.map(Address::from),
            
            page_size: opt(preceded((ws, ",", ws), address)).map(|o| o.and_then(|addr| PageSize::try_from(addr).ok()).unwrap_or_default()),
            
            phys_addr: opt(preceded((ws, ",", ws), address)).map(|o| o.map(Address::from)),
            
            _: (ws, ')', ws, ';', ws)
        }
    }.parse_next(input)
}

/// Parse a protection domain declaration
/// 'ProtectionDomain' ID '(' priority (',' irq (',' budget (',' period)?)?)? ')' ';'
const DEFAULT_BUDGET: u32 = 1_000;
fn protection_domain_decl<'i>(input: &mut &'i str) -> PResult<ProtectionDomainDecl> {
    seq!{ 
        ProtectionDomainDecl {
            _: (kw(keyword::PROTECTION_DOMAIN), ws),
            name: identifier,
            _: ('(', ws),

            //Priority is mandatory
            priority: digit1.try_map(str::parse::<u8>).verify(|&val| val < 255),

            irq: opt(preceded((ws, ",", ws), digit1.try_map(str::parse::<u8>).verify(|&val| val <= 63))),

            budget: opt(preceded((ws, ",", ws), digit1.try_map(str::parse::<u32>))).map(move |v| v.unwrap_or(DEFAULT_BUDGET)),

            period: opt(preceded((ws, ",", ws), digit1.try_map(str::parse::<u32>))).map(move |v| v.unwrap_or(budget)),

            _: (ws, ")", ws, ";", ws)
        }
    }.parse_next(input)
}

/// Parse a sync channel declaration
/// 'Sync' 'Chan' ID '=' pdId '-->' pdId ';'?
fn sync_channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    seq!{
        ChannelDecl {
            kind: "".value(ChannelKind::SyncUni),
            _: (kw(keyword::SYNC), ws, kw(keyword::CHAN), ws),
            name: identifier,
            _: (ws, '=', ws),
            pd_a: identifier,
            _: (ws, sym(symbol::CHANNEL_UNI), ws),
            pd_b: identifier,
            _: opt((";", ws))
        }
    }.parse_next(input)
}

/// Parse an async channel declaration (uni or bidirectional)
/// 'Async'? 'Chan' ID '=' pdId ('<->' | '-->') pdId ';'?
fn async_channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    seq!{
        ChannelDecl {
            _:(ws, opt(kw(keyword::ASYNC)), ws),
             _: kw(keyword::CHAN),
             _: ws,
            name: identifier,
            _: (ws, '=', ws),
            pd_a: identifier,
            kind: delimited(ws, alt((sym(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi), sym(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni))), ws),
            pd_b: identifier,
            _: opt((";", ws))
        }
    }.parse_next(input)
}

/// Parse any channel declaration
fn channel_decl<'i>(input: &mut &'i str) -> PResult<ChannelDecl> {
    alt((sync_channel_decl, async_channel_decl)).parse_next(input)
}

/// Parse a system declaration
/// 'System' '=' pdId ('|||' pdId)* ';'
fn system_decl<'i>(input: &mut &'i str) -> PResult<SystemDecl> {
    seq!{
        SystemDecl {
             _: (ws, kw(keyword::SYSTEM), ws, '=', ws),
             pds: separated(1.., identifier, (ws, sym(symbol::INTERLEAVE), ws)),
             _: (ws, ';', ws)
        }
     }.parse_next(input)
}

// ============================================================================
// Top-level Parsers
// ============================================================================

/// Parse a single declaration
fn declaration<'i>(input: &mut &'i str) -> PResult<Declaration> {
    delimited(ws,
        alt((
            memory_region_decl.map(Declaration::MemoryRegion),
            protection_domain_decl.map(Declaration::ProtectionDomain),
            channel_decl.map(Declaration::Channel),
            system_decl.map(Declaration::System),
        )),
        ws
    ).parse_next(input)
}

pub fn system<'i>(input: &mut &'i str) -> PResult<System> {
    terminated(repeat(0.., declaration), eof)
        .map(|declarations| System { declarations })
        .parse_next(input)
}

pub fn parse(input: &str) -> Result<System, String> {
    system.parse(input).map_err(|e| e.to_string())
}
