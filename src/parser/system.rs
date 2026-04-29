//! Parser for Fiducia System Description (`.fis`) files.
//!
//! Implements grammar rules for parsing `.fis` files, which define system-level
//! declarations: memory regions, protection domains, channels, and system composition.
//!
//! # Example
//!
//! ```
//! let input = r#"
//! MemoryRegion uart(0x1000, 0x1000, 0xFE00_0000);
//! ProtectionDomain driver(200, 33);
//! ProtectionDomain app(100);
//! Chan notify = driver <-> app;
//! System = driver ||| app;
//! "#;
//!
//! let system = fic::parser::parse_system(input).unwrap();
//! assert_eq!(system.declarations.len(), 5);
//! ```

use winnow::combinator::{alt, cut_err, delimited, opt, preceded, repeat, separated};
use winnow::combinator::{eof, seq, terminated};
use winnow::error::{StrContext, StrContextValue};
use winnow::prelude::*;

use super::datatypes::{Address, PageSize};
use super::infoflow::SecurityLabel;
use crate::error::Diagnostic;

use super::ast::{
    ChannelDecl, ChannelKind, Declaration, MemoryRegionDecl, ProtectionDomainDecl, System,
    SystemDecl,
};
use super::lexer::{
    hex, identifier, integer_literal, keyword, offset_of, reserved, symbol, ws, PResult,
};

use super::infoflow::security_label;

// ============================================================================
// Declaration Parsers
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
                name: cut_err(identifier)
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
        Ok(decl)
    }
}

/// Parse a protection domain declaration
/// '`ProtectionDomain`' ID '(' priority (',' irq (',' budget (',' period)?)?)? ')' ';'
const DEFAULT_BUDGET: u32 = 1_000;
fn protection_domain_decl<'i>(
    full_input: &'i str,
) -> impl FnMut(&mut &'i str) -> PResult<ProtectionDomainDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            ProtectionDomainDecl {
                _: (reserved(keyword::PROTECTION_DOMAIN), ws),

                // After ProtectionDomain keyword, commit
                name: cut_err(identifier)
                    .context(StrContext::Label("protection domain name")),
                _: cut_err(('(', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('('))),
                priority: cut_err(integer_literal::<u8>.verify(|&val| val < 255))
                    .context(StrContext::Label("priority"))
                    .context(StrContext::Expected(StrContextValue::Description("integer 0-254"))),

                irq: opt(preceded((ws, ",", ws), opt(integer_literal::<u16>))).map(Option::flatten),
                budget: opt(preceded((ws, ",", ws), opt(integer_literal::<u32>))).map(move |v| v.flatten().unwrap_or(DEFAULT_BUDGET)),
                period: opt(preceded((ws, ",", ws), opt(integer_literal::<u32>))).map(move |v| v.flatten().unwrap_or(budget)),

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

/// Parse a sync channel declaration
/// 'Sync' 'Chan' ID '=' pdId '-->' pdId ';'?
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
                name: cut_err(identifier)
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                pd_a_offset: offset_of(full_input),
                pd_a: cut_err(identifier)
                    .context(StrContext::Label("source protection domain")),
                _: cut_err((ws, reserved(symbol::CHANNEL_UNI), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::StringLiteral("-->"))),
                pd_b_offset: offset_of(full_input),
                pd_b: cut_err(identifier)
                    .context(StrContext::Label("target protection domain")),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse an async channel declaration (uni or bidirectional)
/// 'Async'? 'Chan' ID '=' pdId ('<->' | '-->') pdId ';'?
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
                name: cut_err(identifier)
                    .context(StrContext::Label("channel name")),
                _: cut_err((ws, '=', ws))
                    .context(StrContext::Expected(StrContextValue::CharLiteral('='))),
                pd_a_offset: offset_of(full_input),
                pd_a: cut_err(identifier)
                    .context(StrContext::Label("first protection domain")),
                kind: cut_err(delimited(ws, alt((
                    reserved(symbol::CHANNEL_BI).value(ChannelKind::AsyncBi),
                    reserved(symbol::CHANNEL_UNI).value(ChannelKind::AsyncUni),
                )), ws))
                    .context(StrContext::Label("channel notation"))
                    .context(StrContext::Expected(StrContextValue::Description("'<->' or '-->'")))
                    ,
                pd_b_offset: offset_of(full_input),
                pd_b: cut_err(identifier)
                    .context(StrContext::Label("second protection domain")),
                _: opt((";", ws)),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        decl.span = start..(full_input.len() - input.len());
        Ok(decl)
    }
}

/// Parse any channel declaration (dispatches to sync or async).
fn channel_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<ChannelDecl> + 'i {
    move |input: &mut &'i str| {
        alt((
            sync_channel_decl(full_input),
            async_channel_decl(full_input),
        ))
        .parse_next(input)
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
                pds: cut_err(separated(1.., (offset_of(full_input), identifier).map(|(off, name)| (name, off)), (ws, reserved(symbol::INTERLEAVE), ws)))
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
// Top-level Parsers
// ============================================================================

/// Parse a single declaration.
fn declaration<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Declaration> + 'i {
    move |input: &mut &'i str| {
        delimited(
            ws,
            alt((
                memory_region_decl(full_input).map(Declaration::MemoryRegion),
                protection_domain_decl(full_input).map(Declaration::ProtectionDomain),
                channel_decl(full_input).map(Declaration::Channel),
                system_decl(full_input).map(Declaration::System),
            ))
            .context(StrContext::Label("declaration")),
            ws,
        )
        .parse_next(input)
    }
}

/// Parse a complete `.fis` file into a [`System`] AST (no error recovery).
pub fn system<'i>(input: &mut &'i str) -> PResult<System> {
    let full_input: &str = input;
    terminated(repeat(0.., declaration(full_input)), eof)
        .map(|declarations| System {
            declarations,
            filename: String::new(),
        })
        .parse_next(input)
}

/// Parse a `.fis` system description with error recovery.
///
/// On parse errors, skips to the next `;` and continues collecting
/// declarations and errors. Returns all errors if any occurred.
///
/// # Examples
///
/// ```
/// let system = fic::parser::parse_system("ProtectionDomain pd1(100);").unwrap();
/// assert_eq!(system.declarations.len(), 1);
/// ```
///
/// ```
/// let result = fic::parser::parse_system("not valid syntax;");
/// assert!(result.is_err());
/// ```
pub fn parse(input: &str) -> Result<System, Vec<Diagnostic>> {
    let mut remaining: &str = input;
    let mut declarations = Vec::new();
    let mut errors = Vec::new();

    let _ = ws(&mut remaining);

    while !remaining.is_empty() {
        let checkpoint = remaining;
        match declaration(input).parse_next(&mut remaining) {
            Ok(decl) => {
                // Post-parse data validation for memory regions
                if let Declaration::MemoryRegion(ref mr) = decl {
                    let size = mr.size.value();
                    let page = mr.page_size.value();
                    if size % page != 0 {
                        errors.push(Diagnostic::new(
                            format!(
                                "memory region '{}': size {:#x} is not a multiple of page size {}",
                                mr.name, size, mr.page_size
                            ),
                            mr.span.clone(),
                            input.to_owned(),
                        ));
                    }
                    if let Some(phys) = mr.phys_addr {
                        if !phys.is_aligned(mr.page_size) {
                            errors.push(Diagnostic::new(
                                format!(
                                    "memory region '{}': phys_addr {} is not aligned to page size {}",
                                    mr.name, phys, mr.page_size
                                ),
                                mr.span.clone(),
                                input.to_owned(),
                            ));
                        }
                    }
                }
                declarations.push(decl);
            }
            Err(err) => {
                let ctx_err = err.into_inner().expect("complete input");

                // On Backtrack: remaining == checkpoint (rewound)
                // On Cut: remaining is near the failure point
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
        Ok(System {
            declarations,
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
        assert_eq!(r.budget, DEFAULT_BUDGET);
        assert_eq!(r.period, DEFAULT_BUDGET);
    }

    #[test]
    fn test_parse_pd_with_irq() {
        let input = "ProtectionDomain driver(200, 33);";
        let mut remaining = input;
        let r = protection_domain_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.name, "driver");
        assert_eq!(r.priority, 200);
        assert_eq!(r.irq, Some(33));
        assert_eq!(r.budget, DEFAULT_BUDGET);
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
        assert_eq!(r.budget, DEFAULT_BUDGET);
        assert_eq!(r.period, 2000);
    }

    // --- Channels ---

    #[test]
    fn test_parse_sync_channel() {
        let input = "Sync Chan notify = producer --> consumer;";
        let mut remaining = input;
        let r = sync_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::SyncUni);
        assert_eq!(r.name, "notify");
        assert_eq!(r.pd_a, "producer");
        assert_eq!(r.pd_b, "consumer");
    }

    #[test]
    fn test_parse_async_channel_bidirectional() {
        let input = "Chan ch1 = pd_a <-> pd_b;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(r.name, "ch1");
        assert_eq!(r.pd_a, "pd_a");
        assert_eq!(r.pd_b, "pd_b");
    }

    #[test]
    fn test_parse_async_channel_unidirectional() {
        let input = "Chan tx = sender --> receiver;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncUni);
        assert_eq!(r.name, "tx");
        assert_eq!(r.pd_a, "sender");
        assert_eq!(r.pd_b, "receiver");
    }

    #[test]
    fn test_parse_async_channel_explicit_keyword() {
        let input = "Async Chan ch = a <-> b;";
        let mut remaining = input;
        let r = async_channel_decl(input)(&mut remaining).unwrap();
        assert_eq!(r.kind, ChannelKind::AsyncBi);
        assert_eq!(r.name, "ch");
    }

    #[test]
    fn test_parse_channel_dispatches_correctly() {
        let sync_input = "Sync Chan s = a --> b;";
        let async_input = "Chan a = x <-> y;";
        let mut s = sync_input;
        let mut a = async_input;
        assert_eq!(
            channel_decl(sync_input)(&mut s).unwrap().kind,
            ChannelKind::SyncUni
        );
        assert_eq!(
            channel_decl(async_input)(&mut a).unwrap().kind,
            ChannelKind::AsyncBi
        );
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

    // --- Top-level parse ---

    #[test]
    fn test_parse_empty_system() {
        let result = parse("").unwrap();
        assert!(result.declarations.is_empty());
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
        assert_eq!(result.declarations.len(), 4);
        assert!(matches!(
            result.declarations[0],
            Declaration::MemoryRegion(_)
        ));
        assert!(matches!(
            result.declarations[1],
            Declaration::ProtectionDomain(_)
        ));
        assert!(matches!(result.declarations[2], Declaration::Channel(_)));
        assert!(matches!(result.declarations[3], Declaration::System(_)));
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
        assert_eq!(result.declarations.len(), 2);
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
        assert!(errors[0]
            .to_string()
            .contains("not a multiple of page size"));
    }

    #[test]
    fn test_parse_mr_phys_addr_not_aligned() {
        let input = "MemoryRegion bad(0x1000, 0x1000, 0x1001);";
        let result = parse(input);
        assert!(result.is_err());
        let errors = result.unwrap_err();
        assert!(errors[0].to_string().contains("not aligned to page size"));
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
                assert!(
                    !result.unwrap().declarations.is_empty(),
                    "{}: no declarations",
                    path.display()
                );
            }
        }
    }
}
