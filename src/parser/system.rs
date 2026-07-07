//! Parser for Fiducia System Description (`.fis`) files.
//!
//! Implements grammar rules for parsing `.fis` files, which define system-level
//! declarations: the data layer (struct types and constants, #69), memory
//! regions, protection domains, channels, and system composition. All of
//! these are top-level items of the same `.fis` grammar surface, so their
//! parsers live together in this one file (see [`crate::ast`] for the node
//! type definitions themselves).
//!
//! # Example
//!
//! ```
//! let input = r#"
//! struct Packet { id: uint32; length: uint16; }
//! const RBD_COUNT: int = 64;
//! MemoryRegion uart(0x1000, 0x1000, 0xFE00_0000);
//! ProtectionDomain driver(200, 33);
//! ProtectionDomain app(100);
//! Chan notify = driver <-> app;
//! System = driver ||| app;
//! "#;
//!
//! let system = fic::parser::parse_system(input).unwrap();
//! assert_eq!(system.protection_domains.len(), 2);
//! assert_eq!(system.structs.len(), 1);
//! assert_eq!(system.consts.len(), 1);
//! ```

use winnow::combinator::{alt, cut_err, delimited, opt, preceded, repeat, separated, seq};
use winnow::error::{AddContext, ContextError, ErrMode, StrContext, StrContextValue};

use winnow::prelude::*;

use crate::ast::{
    Address, ChannelBuffer, ChannelDecl, ChannelKind, ConstDecl, DataDecl, MemoryRegionDecl,
    PageSize, ProtectionDomainDecl, SecurityLabel, StructDecl, StructField, System, SystemDecl,
};
use crate::error::Diagnostic;

use super::expr::parse as parse_expr;
use super::infoflow::security_label;

use winnow::ascii::dec_uint;

use super::lexer::{hex, identifier, keyword, offset_of, reserved, symbol, ws, PResult};
use super::types::parse as parse_type;

// ============================================================================
// Declaration Parsers — Memory Region / Protection Domain / System
// ============================================================================

/// Parse a memory region declaration
/// secLabel? '`MemoryRegion`' ID '(' size (',' pageSize)? (',' physAddr)? ')' ';'
fn memory_region_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<MemoryRegionDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            MemoryRegionDecl {
                security_label: opt(security_label).map(|o| o.unwrap_or(SecurityLabel::Low)),
                _: (ws, reserved(keyword::MEMORY_REGION), ws),

                // After MemoryRegion keyword, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("memory region name")),
                _: cut_err((ws, '(', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('('))),
                size: cut_err(hex.map(Address::from))
                    .context(StrContext::Label("memory region size")),

                page_size: opt(preceded((ws, ",", ws), opt(hex.map(Address::from)))).map(|o| o.flatten().and_then(|addr| PageSize::try_from(addr).ok()).unwrap_or_default()),
                phys_addr: opt(preceded((ws, ",", ws), opt(hex.map(Address::from)))).map(Option::flatten),

                _: cut_err((ws, ')', ws, ';', ws))
                    .context(StrContext::Expected(StrContextValue::Description("closing ')' and ';'"))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());

        if !decl.size.is_aligned(decl.page_size) {
            return Err(ErrMode::Cut(ContextError::new().add_context(
                input,
                &input.checkpoint(),
                StrContext::Label(match decl.page_size {
                    PageSize::Small => "size must be a multiple of 0x1000 (4 KiB)",
                    PageSize::Large => "size must be a multiple of 0x200000 (2 MiB)",
                }),
            )));
        }
        if let Some(phys) = decl.phys_addr {
            if !phys.is_aligned(decl.page_size) {
                return Err(ErrMode::Cut(ContextError::new().add_context(
                    input,
                    &input.checkpoint(),
                    StrContext::Label(match decl.page_size {
                        PageSize::Small => "phys_addr must be aligned to 0x1000 (4 KiB)",
                        PageSize::Large => "phys_addr must be aligned to 0x200000 (2 MiB)",
                    }),
                )));
            }
        }

        Ok(decl)
    }
}

/// Parse a protection domain declaration
/// '`ProtectionDomain`' ID '(' priority (',' irq (',' budget (',' period)?)?)? ')' ';'
fn protection_domain_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ProtectionDomainDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ProtectionDomainDecl {
                _: (reserved(keyword::PROTECTION_DOMAIN), ws),

                // After ProtectionDomain keyword, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("protection domain name")),
                _: cut_err(('(', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('('))),
                priority: cut_err(dec_uint::<_, u8, _>.verify(|&val| val < 255))
                    .context(StrContext::Label("priority"))
                    .context(StrContext::Expected(StrContextValue::Description("integer 0-254"))),

                irq: opt(preceded((ws, ",", ws), opt(dec_uint::<_, u16, _>))).map(Option::flatten),
                budget: opt(preceded((ws, ",", ws), opt(dec_uint::<_, u32, _>))).map(move |v| v.flatten().unwrap_or(ProtectionDomainDecl::DEFAULT_BUDGET)),
                period: opt(preceded((ws, ",", ws), opt(dec_uint::<_, u32, _>))).map(move |v| v.flatten().unwrap_or(budget)),

                _: cut_err((ws, ")", ws, ";", ws))
                    .context(StrContext::Expected(StrContextValue::Description("closing ')' and ';'"))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse a system declaration
/// 'System' '=' pdId ('|||' pdId)* ';'
fn system_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<SystemDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            SystemDecl {
                _: (ws, reserved(keyword::SYSTEM), ws),

                // After System keyword, commit
                _: cut_err('=')
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                _: ws,
                pds: cut_err(separated(1.., (offset_of(full_input), identifier).map(|(off, name)| (name.to_string(), off)), (ws, reserved(symbol::INTERLEAVE), ws)))
                    .context(StrContext::Label("system composition")),
                _: cut_err((ws, ';', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

// ============================================================================
// Declaration Parsers — Channel
// ============================================================================

/// Parse a sync channel declaration (infix only).
///
/// ```text
/// Sync Chan name = pdA --> pdB;
/// ```
///
/// Sync channels carry synchronous call/reply semantics. Only unidirectional (`-->`) is supported.
/// The trailing `;` is optional.
fn sync_channel_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ChannelDecl {
                kind: "".value(ChannelKind::SyncUni),
                _: (reserved(keyword::SYNC), ws, reserved(keyword::CHAN), ws),

                // After Sync Chan, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                sender_offset: offset_of(full_input),
                sender: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("source protection domain")),
                _: cut_err((ws, reserved(symbol::CHANNEL_UNI), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("-->"))),
                receiver_offset: offset_of(full_input),
                receiver: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("target protection domain")),
                buffer: "".value(None),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse an async channel declaration (uni or bidirectional, infix only).
///
/// ```text
/// [Async] Chan name = pdA <-> pdB;                    // bidirectional, signal only
/// [Async] Chan name = pdA --> pdB;                    // unidirectional, signal only
/// [Async] Chan name = pdA --> pdB via buf;            // with raw buffer
/// [Async] Chan name = pdA --> pdB via buf<Type>;      // with typed buffer
/// ```
///
/// The `Async` keyword is optional — `Chan` without `Sync` is always async.
/// The `via` clause is optional; when present it names the backing [`MemoryRegion`]
/// and optionally a slot type that partitions the region into typed slots.
/// The trailing `;` is optional.
fn async_channel_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ChannelDecl {
                _: (ws, opt(reserved(keyword::ASYNC)), ws),
                _: reserved(keyword::CHAN),
                _: ws,

                // After Chan keyword, commit
                name: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                sender_offset: offset_of(full_input),
                sender: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("first protection domain")),
                kind: cut_err(delimited(ws, alt((
                    reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                    reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
                )), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::Description("'<->' or '-->'"))),
                receiver_offset: offset_of(full_input),
                receiver: cut_err(identifier.map(str::to_string))
                    .context(StrContext::Label("second protection domain")),
                _: ws,
                buffer: opt(preceded(
                    (reserved(keyword::VIA), ws),
                    seq!(ChannelBuffer {
                        region: identifier.map(str::to_string),
                        payload: opt(delimited(('<', ws), parse_type, (ws, '>'))),
                    }),
                ))
                    .context(StrContext::Label("channel buffer with optional payload type")),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse any channel declaration — dispatches to sync or async based on the leading keyword.
fn channel_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            sync_channel_decl(full_input),
            async_channel_decl(full_input),
        ))
        .parse_next(input)
    }
}

// ============================================================================
// Declaration Parsers — Data layer (struct / const)
// ============================================================================

/// Parse one struct field: `name ':' Type ';'`.
fn struct_field<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<StructField> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut field = seq! {
            StructField {
                _: ws,
                name: identifier.map(str::to_string),
                _: cut_err((ws, ':', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
                ty: cut_err(parse_type).context(StrContext::Label("field type")),
                _: cut_err((ws, ';'))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        field.span = start..(full_input.len() - input.len());
        Ok(field)
    }
}

/// Parse a struct declaration: `'struct' Name '{' field* '}'`.
fn struct_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<StructDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            StructDecl {
                // The `struct` keyword disambiguates; everything after commits.
                _: (ws, reserved(keyword::STRUCT), ws),
                name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("struct name")),
                _: cut_err((ws, '{'))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('{'))),
                fields: repeat(0.., struct_field(full_input)),
                _: cut_err((ws, '}'))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse a constant declaration: `'const' NAME ':' Type '=' expr ';'`.
fn const_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ConstDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ConstDecl {
                // The `const` keyword disambiguates; everything after commits.
                _: (ws, reserved(keyword::CONST), ws),
                name: cut_err(identifier.map(str::to_string)).context(StrContext::Label("constant name")),
                _: cut_err((ws, ':', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(':'))),
                ty: cut_err(parse_type).context(StrContext::Label("constant type")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                value: cut_err(parse_expr(full_input))
                    .context(StrContext::Label("constant value")),
                _: cut_err((ws, ';'))
                    .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse one data-layer item (struct or const declaration).
fn data_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<DataDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            struct_decl(full_input).map(DataDecl::Struct),
            const_decl(full_input).map(DataDecl::Const),
        ))
        .parse_next(input)
    }
}

// ============================================================================
// Top-level Parser
// ============================================================================

/// Dispatch type for the top-level `.fis` parser — separates parsing from
/// mutation so that `alt()` branches don't need simultaneous `&mut System` borrows.
enum Item {
    Data(DataDecl),
    MemoryRegion(MemoryRegionDecl),
    ProtectionDomain(ProtectionDomainDecl),
    Channel(ChannelDecl),
    System(SystemDecl),
}

/// Parse a `.fis` system description with error recovery.
///
/// On parse errors, skips to the next `;` and continues collecting
/// items and errors. Returns all errors if any occurred.
///
/// # Examples
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.protection_domains.len(), 1);
/// ```
///
/// ```
/// let result = fic::parser::parse_system("not valid syntax;");
/// assert!(result.is_err());
/// ```
pub fn parse(input: &str) -> Result<System, Vec<Diagnostic>> {
    let mut remaining: &str = input;
    let mut sys = System {
        structs: Vec::new(),
        consts: Vec::new(),
        memory_regions: Vec::new(),
        protection_domains: Vec::new(),
        channels: Vec::new(),
        system: None,
        filename: String::new(),
    };
    let mut errors = Vec::new();

    let _ = ws(&mut remaining);

    while !remaining.is_empty() {
        let checkpoint = remaining;
        match delimited(
            ws,
            alt((
                data_decl(input).map(Item::Data),
                memory_region_decl(input).map(Item::MemoryRegion),
                protection_domain_decl(input).map(Item::ProtectionDomain),
                channel_decl(input).map(Item::Channel),
                system_decl(input).map(Item::System),
            ))
            .context(StrContext::Label("system item")),
            ws,
        )
        .parse_next(&mut remaining)
        {
            Ok(Item::Data(DataDecl::Struct(s))) => sys.structs.push(s),
            Ok(Item::Data(DataDecl::Const(c))) => sys.consts.push(c),
            Ok(Item::MemoryRegion(mr)) => sys.memory_regions.push(mr),
            Ok(Item::ProtectionDomain(pd)) => sys.protection_domains.push(pd),
            Ok(Item::Channel(ch)) => sys.channels.push(ch),
            Ok(Item::System(s)) => sys.system = Some(s),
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
                // Recovery: skip to next ';' from checkpoint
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
            "unexpected content after declarations".to_string(),
            offset..offset + 1,
            input.to_owned(),
        ));
    }

    if errors.is_empty() {
        Ok(sys)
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
    use crate::ast::{Expr, PrimitiveType, Type};

    // --- MemoryRegion ---

    #[test]
    fn test_parse_memory_region_basic() {
        let input = "MemoryRegion uart(0x1000);";
        let mut remaining = input;
        let r = memory_region_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.name, "uart");
        assert_eq!(r.size, Address::new(0x1000));
        assert_eq!(r.security_label, SecurityLabel::Low);
        assert_eq!(r.page_size, PageSize::Small);
        assert_eq!(r.phys_addr, None);
        assert_eq!(r.span, 0..input.len());
    }

    #[test]
    fn test_parse_memory_region_with_security_label() {
        let input = "High MemoryRegion secret(0x200000);";
        let mut remaining = input;
        let r = memory_region_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.name, "secret");
        assert_eq!(r.security_label, SecurityLabel::High);
    }

    #[test]
    fn test_parse_memory_region_with_page_size() {
        let input = "MemoryRegion buf(0x200000, 0x200000);";
        let mut remaining = input;
        let r = memory_region_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x200000));
        assert_eq!(r.page_size, PageSize::Large);
        assert_eq!(r.phys_addr, None);
    }

    #[test]
    fn test_parse_memory_region_with_phys_addr() {
        let input = "MemoryRegion mmio(0x1000, 0x1000, 0xFE00_0000);";
        let mut remaining = input;
        let r = memory_region_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x1000));
        assert_eq!(r.page_size, PageSize::Small);
        assert_eq!(r.phys_addr, Some(Address::new(0xFE00_0000)));
    }

    #[test]
    fn test_parse_memory_region_skip_page_size() {
        // Skip page_size with empty slot, provide phys_addr
        let input = "MemoryRegion mmio(0x1000, , 0xFE00_0000);";
        let mut remaining = input;
        let r = memory_region_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x1000));
        assert_eq!(r.page_size, PageSize::Small); // default
        assert_eq!(r.phys_addr, Some(Address::new(0xFE00_0000)));
    }

    // --- ProtectionDomain ---

    #[test]
    fn test_parse_pd_priority_only() {
        let input = "ProtectionDomain pd1(100);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.name, "pd1");
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
        assert_eq!(r.period, ProtectionDomainDecl::DEFAULT_BUDGET);
    }

    #[test]
    fn test_parse_pd_with_irq() {
        let input = "ProtectionDomain driver(200, 33);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.name, "driver");
        assert_eq!(r.priority, 200);
        assert_eq!(r.irq, Some(33));
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
    }

    #[test]
    fn test_parse_pd_with_large_irq() {
        let input = "ProtectionDomain pd(100, 159);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.irq, Some(159));
    }

    #[test]
    fn test_parse_pd_with_budget_and_period() {
        let input = "ProtectionDomain rt(250, 10, 500, 2000);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.priority, 250);
        assert_eq!(r.irq, Some(10));
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 2000);
    }

    #[test]
    fn test_parse_pd_period_defaults_to_budget() {
        let input = "ProtectionDomain rt(250, 10, 500);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 500);
    }

    #[test]
    fn test_parse_pd_skip_irq_set_budget() {
        // Skip IRQ with empty slot, provide budget
        let input = "ProtectionDomain pd(100, , 500);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 500); // defaults to budget
    }

    #[test]
    fn test_parse_pd_skip_irq_set_budget_and_period() {
        let input = "ProtectionDomain pd(100, , 500, 2000);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 2000);
    }

    #[test]
    fn test_parse_pd_skip_irq_and_budget() {
        // Skip both IRQ and budget, provide period
        let input = "ProtectionDomain pd(100, , , 2000);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
        assert_eq!(r.period, 2000);
    }

    // --- System ---

    #[test]
    fn test_parse_system_single_pd() {
        let input = "System = main;";
        let mut remaining = input;
        let r = system_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.pds.len(), 1);
        assert_eq!(r.pds[0].0, "main");
    }

    #[test]
    fn test_parse_system_multiple_pds() {
        let input = "System = a ||| b ||| c;";
        let mut remaining = input;
        let r = system_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.pds.len(), 3);
        assert_eq!(r.pds[0].0, "a");
        assert_eq!(r.pds[1].0, "b");
        assert_eq!(r.pds[2].0, "c");
    }

    // --- Channel ---

    #[test]
    fn test_parse_sync_channel() {
        let input = "Sync Chan notify = producer --> consumer;";
        let mut remaining = input;
        let r = sync_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::SyncUni);
        assert_eq!(r.name, "notify");
        assert_eq!(r.sender, "producer");
        assert_eq!(r.receiver, "consumer");
    }

    #[test]
    fn test_parse_async_channel_bidirectional() {
        // implicit and explicit Async keyword both accepted
        for input in &[
            "Chan ch1 = pd_a <-> pd_b;",
            "Async Chan ch1 = pd_a <-> pd_b;",
        ] {
            let mut remaining = *input;
            let r = async_channel_decl(input)(&mut remaining).unwrap();
            assert_eq!(r.kind, ChannelKind::AsyncBi);
            assert_eq!(r.sender, "pd_a");
            assert_eq!(r.receiver, "pd_b");
            assert_eq!(r.buffer, None);
        }
    }

    #[test]
    fn test_parse_async_channel_unidirectional() {
        let input = "Chan tx = sender --> receiver;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncUni);
        assert_eq!(r.name, "tx");
        assert_eq!(r.sender, "sender");
        assert_eq!(r.receiver, "receiver");
        assert_eq!(r.buffer, None);
    }

    #[test]
    fn test_parse_async_channel_raw_buffer() {
        let input = "Chan c = pd1 --> pd2 via buf;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: None
            })
        );
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_primitive() {
        let input = "Chan c = pd1 --> pd2 via buf<uint32>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: Some(Type::Primitive(PrimitiveType::UInt32)),
            })
        );
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_struct() {
        let input = "Chan c = pd1 --> pd2 via ring_buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "ring_buf".to_string(),
                payload: Some(Type::Struct("Packet".to_string())),
            })
        );
    }

    #[test]
    fn test_parse_async_channel_bidirectional_typed_buffer() {
        let input = "Chan c = pd1 <-> pd2 via buf<Packet>;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: Some(Type::Struct("Packet".to_string())),
            })
        );
    }

    // Guard: payload requires a buffer — `<Type>` without `via buf` must not be silently
    // captured. The channel parses successfully up to `pd2`, leaves `<uint32>` unconsumed,
    // and the outer parser would then reject the leftover token.
    #[test]
    fn test_payload_without_buffer_not_captured() {
        let input = "Chan c = pd1 --> pd2 <uint32>";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, None);
        assert_eq!(remaining, "<uint32>"); // left unconsumed, not silently swallowed
    }

    // Guard: `via` without a following identifier must backtrack cleanly — the whole
    // `via <Type>` sequence is left unconsumed rather than partially consumed or
    // mistakenly producing `payload = Some`.
    #[test]
    fn test_via_without_identifier_backtracks() {
        let input = "Chan c = pd1 --> pd2 via <uint32>";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.buffer, None);
        assert_eq!(remaining, "via <uint32>"); // backtracked fully, nothing consumed
    }

    // --- Data (struct / const) ---

    fn parse_one_data(input: &str) -> DataDecl {
        let mut remaining = input;
        data_decl(input)(&mut remaining).unwrap()
    }

    #[test]
    fn test_struct_basic() {
        let DataDecl::Struct(s) =
            parse_one_data("struct Packet {\n    id: uint32;\n    length: uint16;\n}")
        else {
            panic!("expected struct")
        };
        assert_eq!(s.name, "Packet");
        assert_eq!(s.fields.len(), 2);
        assert_eq!(s.fields[0].name, "id");
        assert_eq!(s.fields[0].ty, Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(s.fields[1].name, "length");
    }

    #[test]
    fn test_struct_empty() {
        let DataDecl::Struct(s) = parse_one_data("struct Unit {}") else {
            panic!("expected struct")
        };
        assert!(s.fields.is_empty());
    }

    #[test]
    fn test_struct_nested_field_type() {
        let DataDecl::Struct(s) = parse_one_data("struct Header { packet: Packet; flags: uint8; }")
        else {
            panic!("expected struct")
        };
        assert_eq!(s.fields[0].ty, Type::Struct("Packet".to_string()));
    }

    #[test]
    fn test_struct_missing_semicolon_rejected() {
        let input = "struct P { id: uint32 }";
        let mut remaining = input;
        assert!(data_decl(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_const_literal() {
        let DataDecl::Const(c) = parse_one_data("const RBD_COUNT: int = 64;") else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RBD_COUNT");
        assert_eq!(c.ty, Type::Primitive(PrimitiveType::Int));
    }

    #[test]
    fn test_const_expression_rhs() {
        // Full Expr grammar in const position: folding happens in the pass.
        let DataDecl::Const(c) =
            parse_one_data("const RING_BYTES: int = RBD_COUNT * sizeof(Packet);")
        else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RING_BYTES");
        assert!(matches!(c.value, Expr::Binary { .. }));
    }

    #[test]
    fn test_const_missing_type_rejected() {
        let input = "const N = 4;";
        let mut remaining = input;
        assert!(data_decl(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_struct_span_bounds() {
        let src = "struct P { id: uint32; }";
        let DataDecl::Struct(s) = parse_one_data(src) else {
            panic!()
        };
        assert_eq!(&src[s.span.clone()], src);
    }

    // --- Top-level parse ---

    #[test]
    fn test_parse_empty_system() {
        let result = parse("").unwrap();
        assert!(result.memory_regions.is_empty());
        assert!(result.protection_domains.is_empty());
        assert!(result.channels.is_empty());
        assert!(result.system.is_none());
    }

    #[test]
    fn test_parse_full_system() {
        let input = r#"
Low MemoryRegion buf(0x1000);
ProtectionDomain pd1(100);
Chan ch = pd1 <-> pd2;
System = pd1 ||| pd2;
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.memory_regions.len(), 1);
        assert_eq!(result.protection_domains.len(), 1);
        assert_eq!(result.channels.len(), 1);
        assert!(result.system.is_some());
    }

    #[test]
    fn test_parse_system_with_comments() {
        let input = r#"
// Line comment
ProtectionDomain pd1(100);
/* Block comment */
ProtectionDomain pd2(200);
"#;
        let result = parse(input).unwrap();
        assert_eq!(result.protection_domains.len(), 2);
    }

    #[test]
    fn test_parse_rejects_trailing_garbage() {
        let input = "ProtectionDomain pd1(100); garbage";
        assert!(parse(input).is_err());
    }

    // --- Data validation ---

    #[test]
    fn test_parse_mr_size_not_aligned() {
        let input = "MemoryRegion bad(0x1001);";
        let result = parse(input);
        assert!(result.is_err());
        let errors = result.unwrap_err();
        assert!(errors[0].to_string().contains("multiple of 0x1000 (4 KiB)"));
    }

    #[test]
    fn test_parse_mr_phys_addr_not_aligned() {
        let input = "MemoryRegion bad(0x1000, 0x1000, 0x1001);";
        let result = parse(input);
        assert!(result.is_err());
        let errors = result.unwrap_err();
        assert!(errors[0].to_string().contains("aligned to 0x1000 (4 KiB)"));
    }

    /// Parse all `.fis` fixture files in `tests/` and verify they parse without errors.
    #[test]
    fn test_all_fis_fixtures_parse() {
        use std::fs;
        use std::path::Path;

        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        for entry in fs::read_dir(&dir).expect("failed to read tests/") {
            let path = entry.unwrap().path();
            if path.extension().map_or(false, |e| e == "fis") {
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
                let result = result.unwrap();
                assert!(
                    !result.protection_domains.is_empty()
                        || !result.memory_regions.is_empty()
                        || !result.channels.is_empty()
                        || result.system.is_some(),
                    "{}: no declarations",
                    path.display()
                );
            }
        }
    }
}
