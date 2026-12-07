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
//! const RBD_COUNT: uint = 64;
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

use std::path::PathBuf;

use winnow::combinator::{alt, cut_err, delimited, not, opt, preceded, separated, seq, terminated};
use winnow::error::{AddContext, ContextError, ErrMode, StrContext, StrContextValue};

use winnow::prelude::*;

use crate::ast::{
    Address, BeltDecl, ChannelBuffer, ChannelDecl, ChannelKind, ConveyorDecl, DataDecl, Member,
    MemoryRegionDecl, PageSize, ProtectionDomainDecl, SecurityLabel, System, SystemDecl,
};
use crate::error::Diagnostic;

use super::data::data_decl;
use super::recovery::parse_with_recovery;

use winnow::ascii::dec_uint;

use super::lexer::{hex, identifier, keyword, offset, reserved, symbol, ws, Input, PResult};
use super::types::{array_size, parse as parse_type, security_label};

// ============================================================================
// Declaration Parsers — Memory Region / Protection Domain / System
// ============================================================================

/// Parse a memory region declaration
/// secLabel? '`MemoryRegion`' ID '(' size (',' pageSize)? (',' physAddr)? ')' ';'
fn memory_region_decl(input: &mut Input<'_>) -> PResult<MemoryRegionDecl> {
    let (mut decl, span) = seq! {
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
    .with_span()
    .parse_next(input)?;
    decl.span = span;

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

/// Parse a protection domain declaration
/// '`ProtectionDomain`' ID '(' priority (',' irq (',' budget (',' period)?)?)? ')' ';'
fn protection_domain_decl(input: &mut Input<'_>) -> PResult<ProtectionDomainDecl> {
    let (mut decl, span) = seq! {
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
            // The front end binds the `.fi`.
            fi: "".value(PathBuf::new()),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

/// Parse a system declaration
/// 'System' '=' pdId ('|||' pdId)* ';'
fn system_decl(input: &mut Input<'_>) -> PResult<SystemDecl> {
    let (mut decl, span) = seq! {
        SystemDecl {
            _: (ws, reserved(keyword::SYSTEM), ws),

            // After System keyword, commit
            _: cut_err('=')
                .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
            _: ws,
            pds: cut_err(separated(1.., (offset, identifier).map(|(off, name)| (name.to_string(), off)), (ws, reserved(symbol::INTERLEAVE), ws)))
                .context(StrContext::Label("system composition")),
            _: cut_err((ws, ';', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral(';'))),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

// ============================================================================
// Declaration Parsers — Channel
// ============================================================================

/// Parse a buffered-capable channel declaration: the async unidirectional channel.
///
/// ```text
/// [Async] Chan name = pdA --> pdB;                    // signal only
/// [Async] Chan name = pdA --> pdB via buf<Type>;      // with a buffer
/// ```
///
/// The `Async` keyword is optional — `Chan` without `Sync` is always async.
/// The `via` clause is optional; when present it names the backing [`MemoryRegion`]
/// and the slot type, which every buffer names.
/// The trailing `;` is optional. Any other arrow backtracks to [`signal_channel_decl`].
fn async_channel_decl(input: &mut Input<'_>) -> PResult<ChannelDecl> {
    let start = offset(input)?;
    let mut decl = seq! {
        ChannelDecl {
            _: (ws, opt(reserved(keyword::ASYNC)), ws),
            _: reserved(keyword::CHAN),
            _: cut_err(not((ws, '<')))
                .context(StrContext::Label("channel type"))
                .context(StrContext::Expected(StrContextValue::Description(
                    "no type on an async channel: `Chan<T>` is for `Sync` channels; a buffered one names its type in `via region<T>`",
                ))),
            _: ws,

            // After Chan keyword, commit
            name: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("channel name")),
            _: cut_err((ws, '=', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
            sender_offset: offset,
            sender: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("first protection domain")),
            kind: delimited(ws, reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni), ws),
            receiver_offset: offset,
            receiver: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("second protection domain")),
            _: ws,
            buffer: opt(preceded(
                (reserved(keyword::VIA), ws),
                cut_err(seq!(ChannelBuffer {
                    region: identifier.map(str::to_string),
                    _: ('<', ws),
                    payload: parse_type,
                    capacity: opt(preceded((ws, ',', ws), array_size)),
                    _: (ws, '>'),
                }))
                .context(StrContext::Expected(StrContextValue::Description(
                    "a buffer, its payload type and optionally its capacity: `via region<T>` or `via region<T, N>`",
                ))),
            ))
                .context(StrContext::Label("channel buffer")),
            _: opt((";", ws)),
            payload: "".value(None),
            span: "".value(0..0usize),
        }
    }
    .parse_next(input)?;
    decl.span = start..offset(input)?;
    Ok(decl)
}

/// Parse a channel declaration that carries no buffer: the sync channel and the
/// async bidirectional one.
///
/// ```text
/// Sync Chan name = pdA --> pdB;
/// Sync Chan<T> name = pdA --> pdB;    // carries a `T` in the message registers
/// [Async] Chan name = pdA <-> pdB;
/// ```
///
/// Sync channels carry synchronous call/reply semantics; only `-->` is supported.
/// A `via` after either is an error at the `via`: a buffered channel is one-way
/// and asynchronous, so it is [`async_channel_decl`]'s.
/// The trailing `;` is optional.
fn signal_channel_decl(input: &mut Input<'_>) -> PResult<ChannelDecl> {
    let start = offset(input)?;
    let sync = delimited(
        ws,
        opt(alt((
            reserved(keyword::SYNC).value(true),
            reserved(keyword::ASYNC).value(false),
        ))),
        ws,
    )
    .map(|sync| sync == Some(true))
    .parse_next(input)?;
    let mut decl = seq! {
        ChannelDecl {
            _: reserved(keyword::CHAN),
            payload: opt(preceded(
                (ws, '<', ws),
                cut_err(terminated(parse_type, (ws, '>')))
                    .context(StrContext::Expected(StrContextValue::Description(
                        "the value's type: `Sync Chan<T>`",
                    ))),
            )),
            _: ws,

            // After Chan keyword, commit
            name: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("channel name")),
            _: cut_err((ws, '=', ws))
                .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
            sender_offset: offset,
            sender: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("first protection domain")),
            kind: cut_err(
                delimited(ws, alt((
                    reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                    reserved(symbol::CHANNEL_UNI).value(ChannelKind::SyncUni),
                )), ws)
                .verify(|kind| (*kind == ChannelKind::SyncUni) == sync))
                .context(StrContext::Label("channel notation"))
                .context(StrContext::Expected(StrContextValue::Description(
                    if sync { "'-->'" } else { "'<->' or '-->'" },
                ))),
            receiver_offset: offset,
            receiver: cut_err(identifier.map(str::to_string))
                .context(StrContext::Label("second protection domain")),
            _: ws,
            _: cut_err(not(reserved(keyword::VIA)))
                .context(StrContext::Label("channel buffer"))
                .context(StrContext::Expected(StrContextValue::Description(
                    "no buffer on a signal-only channel: declare a buffered channel as an async '-->'",
                ))),
            buffer: "".value(None),
            _: opt((";", ws)),
            span: "".value(0..0usize),
        }
    }
    .parse_next(input)?;
    decl.span = start..offset(input)?;
    Ok(decl)
}

/// Parse any channel declaration: the buffered-capable `-->` first, which backtracks
/// on any other arrow or on `Sync`.
fn channel_decl(input: &mut Input<'_>) -> PResult<ChannelDecl> {
    alt((async_channel_decl, signal_channel_decl)).parse_next(input)
}

// ============================================================================
// Declaration Parsers — Belt / Conveyor
// ============================================================================

/// A name with its span: a queue of a belt, or a belt of a conveyor.
fn member(input: &mut Input<'_>) -> PResult<Member> {
    identifier
        .with_span()
        .map(|(name, span)| Member {
            name: name.to_string(),
            span,
        })
        .parse_next(input)
}

/// Parse a belt declaration: a set of queues, a bar joining the branches of
/// a fork or of a merge.
///
/// ```text
/// belt name = { q1, q2, q3 | q4 };
/// ```
///
/// The trailing `;` is optional.
fn belt_decl(input: &mut Input<'_>) -> PResult<BeltDecl> {
    let start = offset(input)?;
    let (name, groups) = seq!(
        _: (ws, reserved(keyword::BELT), ws),

        // After the keyword, commit
        cut_err(member).context(StrContext::Label("belt name")),
        _: cut_err((ws, '=', ws, '{', ws))
            .context(StrContext::Expected(StrContextValue::Description(
                "a set of queues: `= { q1, q2 | q3 }`",
            ))),
        cut_err(separated(
            1..,
            separated(1.., member, (ws, symbol::BITWISE_OR, ws)).map(|group: Vec<Member>| group),
            (ws, ',', ws),
        ))
        .context(StrContext::Label("belt queues")),
        _: cut_err((ws, '}', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
        _: opt((";", ws)),
    )
    .parse_next(input)?;
    Ok(BeltDecl {
        name: name.name,
        groups,
        name_span: name.span,
        span: start..offset(input)?,
    })
}

/// Parse a conveyor declaration: a set of belts.
///
/// ```text
/// Conveyor name = { belt1, belt2 };
/// ```
///
/// The trailing `;` is optional.
fn conveyor_decl(input: &mut Input<'_>) -> PResult<ConveyorDecl> {
    let start = offset(input)?;
    let (name, belts) = seq!(
        _: (ws, reserved(keyword::CONVEYOR), ws),

        // After the keyword, commit
        cut_err(member).context(StrContext::Label("conveyor name")),
        _: cut_err((ws, '=', ws, '{', ws))
            .context(StrContext::Expected(StrContextValue::Description(
                "a set of belts: `= { belt1, belt2 }`",
            ))),
        cut_err(separated(1.., member, (ws, ',', ws))).context(StrContext::Label("conveyor belts")),
        _: cut_err((ws, '}', ws))
            .context(StrContext::Expected(StrContextValue::CharLiteral('}'))),
        _: opt((";", ws)),
    )
    .parse_next(input)?;
    Ok(ConveyorDecl {
        name: name.name,
        belts,
        name_span: name.span,
        span: start..offset(input)?,
    })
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
    Belt(BeltDecl),
    Conveyor(ConveyorDecl),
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
    let mut sys = System {
        structs: Vec::new(),
        consts: Vec::new(),
        memory_regions: Vec::new(),
        protection_domains: Vec::new(),
        channels: Vec::new(),
        belts: Vec::new(),
        conveyors: Vec::new(),
        system: None,
        filename: String::new(),
    };

    let errors = parse_with_recovery(
        input,
        "unexpected content after declarations",
        alt((
            data_decl.map(Item::Data),
            memory_region_decl.map(Item::MemoryRegion),
            protection_domain_decl.map(Item::ProtectionDomain),
            channel_decl.map(Item::Channel),
            belt_decl.map(Item::Belt),
            conveyor_decl.map(Item::Conveyor),
            system_decl.map(Item::System),
        ))
        .context(StrContext::Label("system item")),
        |item, _errors| match item {
            Item::Data(DataDecl::Struct(s)) => sys.structs.push(s),
            Item::Data(DataDecl::Const(c)) => sys.consts.push(c),
            Item::MemoryRegion(mr) => sys.memory_regions.push(mr),
            Item::ProtectionDomain(pd) => sys.protection_domains.push(pd),
            Item::Channel(ch) => sys.channels.push(ch),
            Item::Belt(b) => sys.belts.push(b),
            Item::Conveyor(c) => sys.conveyors.push(c),
            Item::System(s) => sys.system = Some(s),
        },
    );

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
    use crate::ast::{ArraySize, ExprKind, PrimitiveType, Type};
    use winnow::stream::LocatingSlice;

    // --- belt / Conveyor ---

    #[test]
    fn a_belt_is_a_set_of_queues_with_bars_at_forks() {
        let sys =
            parse("belt rx_active = { rx_used, rx_drv_active, cpy_rx0_active | cpy_rx1_active };")
                .unwrap();
        let belt = &sys.belts[0];
        assert_eq!(belt.name, "rx_active");
        let groups: Vec<Vec<&str>> = belt
            .groups
            .iter()
            .map(|g| g.iter().map(|m| m.name.as_str()).collect())
            .collect();
        assert_eq!(
            groups,
            [
                vec!["rx_used"],
                vec!["rx_drv_active"],
                vec!["cpy_rx0_active", "cpy_rx1_active"]
            ]
        );
        assert_eq!(belt.queues().count(), 4);
    }

    #[test]
    fn a_conveyor_is_a_set_of_belts() {
        let sys = parse("Conveyor rx = { rx_active, rx_free }").unwrap();
        let conveyor = &sys.conveyors[0];
        assert_eq!(conveyor.name, "rx");
        let belts: Vec<&str> = conveyor.belts.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(belts, ["rx_active", "rx_free"]);
    }

    #[test]
    fn an_empty_belt_or_conveyor_is_rejected() {
        assert!(parse("belt b = { };").is_err());
        assert!(parse("Conveyor c = { };").is_err());
        assert!(parse("belt b = a, c;").is_err());
    }

    // --- MemoryRegion ---

    #[test]
    fn test_parse_memory_region_basic() {
        let input = "MemoryRegion uart(0x1000);";
        let mut remaining = LocatingSlice::new(input);
        let r = memory_region_decl(&mut remaining).unwrap();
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
        let mut remaining = LocatingSlice::new(input);
        let r = memory_region_decl(&mut remaining).unwrap();
        assert_eq!(r.name, "secret");
        assert_eq!(r.security_label, SecurityLabel::High);
    }

    #[test]
    fn test_parse_memory_region_with_page_size() {
        let input = "MemoryRegion buf(0x200000, 0x200000);";
        let mut remaining = LocatingSlice::new(input);
        let r = memory_region_decl(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x0020_0000));
        assert_eq!(r.page_size, PageSize::Large);
        assert_eq!(r.phys_addr, None);
    }

    #[test]
    fn test_parse_memory_region_with_phys_addr() {
        let input = "MemoryRegion mmio(0x1000, 0x1000, 0xFE00_0000);";
        let mut remaining = LocatingSlice::new(input);
        let r = memory_region_decl(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x1000));
        assert_eq!(r.page_size, PageSize::Small);
        assert_eq!(r.phys_addr, Some(Address::new(0xFE00_0000)));
    }

    #[test]
    fn test_parse_memory_region_skip_page_size() {
        // Skip page_size with empty slot, provide phys_addr
        let input = "MemoryRegion mmio(0x1000, , 0xFE00_0000);";
        let mut remaining = LocatingSlice::new(input);
        let r = memory_region_decl(&mut remaining).unwrap();
        assert_eq!(r.size, Address::new(0x1000));
        assert_eq!(r.page_size, PageSize::Small); // default
        assert_eq!(r.phys_addr, Some(Address::new(0xFE00_0000)));
    }

    // --- ProtectionDomain ---

    #[test]
    fn test_parse_pd_priority_only() {
        let input = "ProtectionDomain pd1(100);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.name, "pd1");
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
        assert_eq!(r.period, ProtectionDomainDecl::DEFAULT_BUDGET);
    }

    #[test]
    fn test_parse_pd_with_irq() {
        let input = "ProtectionDomain driver(200, 33);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.name, "driver");
        assert_eq!(r.priority, 200);
        assert_eq!(r.irq, Some(33));
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
    }

    #[test]
    fn test_parse_pd_with_large_irq() {
        let input = "ProtectionDomain pd(100, 159);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.irq, Some(159));
    }

    #[test]
    fn test_parse_pd_with_budget_and_period() {
        let input = "ProtectionDomain rt(250, 10, 500, 2000);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.priority, 250);
        assert_eq!(r.irq, Some(10));
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 2000);
    }

    #[test]
    fn test_parse_pd_period_defaults_to_budget() {
        let input = "ProtectionDomain rt(250, 10, 500);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 500);
    }

    #[test]
    fn test_parse_pd_skip_irq_set_budget() {
        // Skip IRQ with empty slot, provide budget
        let input = "ProtectionDomain pd(100, , 500);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 500); // defaults to budget
    }

    #[test]
    fn test_parse_pd_skip_irq_set_budget_and_period() {
        let input = "ProtectionDomain pd(100, , 500, 2000);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, 500);
        assert_eq!(r.period, 2000);
    }

    #[test]
    fn test_parse_pd_skip_irq_and_budget() {
        // Skip both IRQ and budget, provide period
        let input = "ProtectionDomain pd(100, , , 2000);";
        let mut remaining = LocatingSlice::new(input);
        let r = protection_domain_decl(&mut remaining).unwrap();
        assert_eq!(r.priority, 100);
        assert_eq!(r.irq, None);
        assert_eq!(r.budget, ProtectionDomainDecl::DEFAULT_BUDGET);
        assert_eq!(r.period, 2000);
    }

    // --- System ---

    #[test]
    fn test_parse_system_single_pd() {
        let input = "System = main;";
        let mut remaining = LocatingSlice::new(input);
        let r = system_decl(&mut remaining).unwrap();
        assert_eq!(r.pds.len(), 1);
        assert_eq!(r.pds[0].0, "main");
    }

    #[test]
    fn test_parse_system_multiple_pds() {
        let input = "System = a ||| b ||| c;";
        let mut remaining = LocatingSlice::new(input);
        let r = system_decl(&mut remaining).unwrap();
        assert_eq!(r.pds.len(), 3);
        assert_eq!(r.pds[0].0, "a");
        assert_eq!(r.pds[1].0, "b");
        assert_eq!(r.pds[2].0, "c");
    }

    // --- Channel ---

    #[test]
    fn test_parse_sync_channel() {
        let input = "Sync Chan notify = producer --> consumer;";
        let mut remaining = LocatingSlice::new(input);
        let r = signal_channel_decl(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::SyncUni);
        assert_eq!(r.name, "notify");
        assert_eq!(r.sender, "producer");
        assert_eq!(r.receiver, "consumer");
    }

    #[test]
    fn a_sync_channel_may_carry_a_type() {
        for input in [
            "Sync Chan<Req> ask = client --> server;",
            "Sync Chan < int32 > ask = client --> server;",
        ] {
            let r = channel_decl(&mut LocatingSlice::new(input)).unwrap();
            assert_eq!(r.kind, ChannelKind::SyncUni, "{input}");
            assert_eq!(r.name, "ask", "{input}");
            assert!(r.payload.is_some(), "{input}");
            assert_eq!(r.buffer, None, "{input}");
        }
        let r = channel_decl(&mut LocatingSlice::new("Sync Chan ask = a --> b;")).unwrap();
        assert!(r.payload.is_none());
    }

    #[test]
    fn an_async_channel_carries_no_type() {
        for input in [
            "Chan<int32> c = a --> b;",
            "Async Chan<int32> c = a --> b;",
            "Chan<int32> c = a <-> b;",
        ] {
            let err = channel_decl(&mut LocatingSlice::new(input)).unwrap_err();
            assert!(
                format!("{err:?}").contains("`Chan<T>` is for `Sync` channels"),
                "{input}: {err:?}"
            );
        }
    }

    #[test]
    fn test_parse_async_channel_bidirectional() {
        // implicit and explicit Async keyword both accepted
        for input in &[
            "Chan ch1 = pd_a <-> pd_b;",
            "Async Chan ch1 = pd_a <-> pd_b;",
        ] {
            let mut remaining = LocatingSlice::new(*input);
            let r = channel_decl(&mut remaining).unwrap();
            assert_eq!(r.kind, ChannelKind::AsyncBi);
            assert_eq!(r.sender, "pd_a");
            assert_eq!(r.receiver, "pd_b");
            assert_eq!(r.buffer, None);
        }
    }

    #[test]
    fn test_parse_async_channel_unidirectional() {
        let input = "Chan tx = sender --> receiver;";
        let mut remaining = LocatingSlice::new(input);
        let r = async_channel_decl(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncUni);
        assert_eq!(r.name, "tx");
        assert_eq!(r.sender, "sender");
        assert_eq!(r.receiver, "receiver");
        assert_eq!(r.buffer, None);
    }

    #[test]
    fn a_buffer_without_a_type_is_rejected() {
        let input = "Chan c = pd1 --> pd2 via buf;";
        let mut remaining = LocatingSlice::new(input);
        assert!(async_channel_decl(&mut remaining).is_err());
    }

    #[test]
    fn a_buffer_may_declare_its_capacity() {
        for (input, capacity) in [
            (
                "Chan c = pd1 --> pd2 via buf<Buf, 512>;",
                ArraySize::Lit(512),
            ),
            (
                "Chan c = pd1 --> pd2 via buf< Buf ,NUM_BUFFERS >;",
                ArraySize::Named("NUM_BUFFERS".to_string()),
            ),
        ] {
            let mut remaining = LocatingSlice::new(input);
            let r = async_channel_decl(&mut remaining).unwrap();
            assert_eq!(
                r.buffer,
                Some(ChannelBuffer {
                    region: "buf".to_string(),
                    payload: Type::Struct("Buf".to_string()),
                    capacity: Some(capacity),
                }),
                "{input}"
            );
        }
        let mut remaining = LocatingSlice::new("Chan c = pd1 --> pd2 via buf<Buf, >;");
        assert!(async_channel_decl(&mut remaining).is_err());
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_primitive() {
        let input = "Chan c = pd1 --> pd2 via buf<uint32>;";
        let mut remaining = LocatingSlice::new(input);
        let r = async_channel_decl(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "buf".to_string(),
                payload: Type::Primitive(PrimitiveType::UInt32),
                capacity: None,
            })
        );
    }

    #[test]
    fn test_parse_async_channel_typed_buffer_struct() {
        let input = "Chan c = pd1 --> pd2 via ring_buf<Packet>;";
        let mut remaining = LocatingSlice::new(input);
        let r = async_channel_decl(&mut remaining).unwrap();
        assert_eq!(
            r.buffer,
            Some(ChannelBuffer {
                region: "ring_buf".to_string(),
                payload: Type::Struct("Packet".to_string()),
                capacity: None,
            })
        );
    }

    // A buffered channel is one-way: `via` after `<->` is rejected at the `via`.
    #[test]
    fn a_bidirectional_channel_has_no_buffer() {
        let input = "Chan c = pd1 <-> pd2 via buf<Packet>;";
        let errors = parse(input).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        let message = errors[0].message();
        assert!(
            message.contains("no buffer on a signal-only channel"),
            "{message}"
        );
        let via = input.find("via").unwrap();
        assert_eq!(errors[0].span().start, via);
        // The same declaration with `-->` parses.
        assert!(parse("Chan c = pd1 --> pd2 via buf<Packet>;").is_ok());
    }

    // A synchronous channel has no buffer either: `via` is rejected at the `via`.
    #[test]
    fn a_sync_channel_has_no_buffer() {
        let input = "Sync Chan c = pd1 --> pd2 via buf<Packet>;";
        let errors = parse(input).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        let message = errors[0].message();
        assert!(
            message.contains("no buffer on a signal-only channel"),
            "{message}"
        );
        assert_eq!(errors[0].span().start, input.find("via").unwrap());
        assert!(parse("Sync Chan c = pd1 --> pd2 ;").is_ok());
    }

    // The buffered parser backtracks on any other arrow, so a bad one is the signal
    // parser's error, and `Sync` takes only `-->`.
    #[test]
    fn a_bad_channel_arrow_is_reported() {
        for (input, expected) in [
            ("Chan c = pd1 => pd2;", "expected '<->' or '-->'"),
            ("Sync Chan c = pd1 <-> pd2;", "expected '-->'"),
        ] {
            let errors = parse(input).unwrap_err();
            assert_eq!(errors.len(), 1, "{input}: {errors:?}");
            let message = errors[0].message();
            assert!(message.contains(expected), "{input}: {message}");
        }
    }

    // Guard: payload requires a buffer — `<Type>` without `via buf` must not be silently
    // captured. The channel parses successfully up to `pd2`, leaves `<uint32>` unconsumed,
    // and the outer parser would then reject the leftover token.
    #[test]
    fn test_payload_without_buffer_not_captured() {
        let input = "Chan c = pd1 --> pd2 <uint32>";
        let mut remaining = LocatingSlice::new(input);
        let r = async_channel_decl(&mut remaining).unwrap();
        assert_eq!(r.buffer, None);
        assert_eq!(*remaining, "<uint32>"); // left unconsumed, not silently swallowed
    }

    // `via` commits to a buffer: one with no region is an error.
    #[test]
    fn a_buffer_without_a_region_is_rejected() {
        let input = "Chan c = pd1 --> pd2 via <uint32>";
        let mut remaining = LocatingSlice::new(input);
        assert!(async_channel_decl(&mut remaining).is_err());
    }

    // --- Data (struct / const) ---

    fn parse_one_data(input: &str) -> DataDecl {
        let mut remaining = LocatingSlice::new(input);
        data_decl(&mut remaining).unwrap()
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
        assert!(s.fields.is_empty(), "{:?}", s.fields);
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
    fn test_struct_packed() {
        let src = "@attr(packed)\nstruct P { a: uint8; b: uint32; }";
        let DataDecl::Struct(s) = parse_one_data(src) else {
            panic!("expected struct")
        };
        assert!(s.packed);
        assert_eq!(&src[s.span.clone()], src, "the span covers the annotation");
        let DataDecl::Struct(s) = parse_one_data("struct P {}") else {
            panic!("expected struct")
        };
        assert!(!s.packed, "padded by default");
    }

    #[test]
    fn test_attr_rejects_an_unknown_attribute_or_a_const() {
        for input in [
            "@attr(aligned) struct P {}",
            "@attr(packed) const N: uint = 1;",
        ] {
            let mut remaining = LocatingSlice::new(input);
            assert!(
                matches!(data_decl(&mut remaining), Err(ErrMode::Cut(_))),
                "{input}"
            );
        }
    }

    #[test]
    fn test_struct_missing_semicolon_rejected() {
        let input = "struct P { id: uint32 }";
        let mut remaining = LocatingSlice::new(input);
        assert!(data_decl(&mut remaining).is_err());
    }

    #[test]
    fn test_const_literal() {
        let DataDecl::Const(c) = parse_one_data("const RBD_COUNT: uint = 64;") else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RBD_COUNT");
        assert_eq!(c.ty, Type::Primitive(PrimitiveType::UInt));
    }

    #[test]
    fn test_const_expression_rhs() {
        // Full Expr grammar in const position: folding happens in the pass.
        let DataDecl::Const(c) =
            parse_one_data("const RING_BYTES: uint = RBD_COUNT * sizeof(Packet);")
        else {
            panic!("expected const")
        };
        assert_eq!(c.name, "RING_BYTES");
        assert!(matches!(c.value.kind, ExprKind::Binary { .. }));
    }

    #[test]
    fn test_const_missing_type_rejected() {
        let input = "const N = 4;";
        let mut remaining = LocatingSlice::new(input);
        assert!(data_decl(&mut remaining).is_err());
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
        let input = r"
Low MemoryRegion buf(0x1000);
ProtectionDomain pd1(100);
Chan ch = pd1 <-> pd2;
System = pd1 ||| pd2;
";
        let result = parse(input).unwrap();
        assert_eq!(result.memory_regions.len(), 1);
        assert_eq!(result.protection_domains.len(), 1);
        assert_eq!(result.channels.len(), 1);
        assert!(result.system.is_some());
    }

    #[test]
    fn test_parse_system_with_comments() {
        let input = r"
// Line comment
ProtectionDomain pd1(100);
/* Block comment */
ProtectionDomain pd2(200);
";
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
            if path.extension().is_some_and(|e| e == "fis") {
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
