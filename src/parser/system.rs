//! Parser for Fiducia System Description (`.fis`) files.
//!
//! Implements grammar rules for parsing `.fis` files, which define system-level
//! declarations: the data layer (struct types and constants, #69), memory
//! regions, protection domains, channels, and system composition.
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

use serde::Serialize;
use std::ops::Range;
use winnow::combinator::{alt, cut_err, delimited, opt, preceded, separated, seq};
use winnow::error::{AddContext, ContextError, ErrMode, StrContext, StrContextValue};

use winnow::prelude::*;

use crate::error::Diagnostic;

use super::infoflow::{security_label, SecurityLabel};
use super::parse_channel;
use super::types::{Address, PageSize};

use winnow::ascii::dec_uint;

use super::ast::{ChannelDecl, DataDecl, System};
use super::lexer::{hex, identifier, keyword, offset_of, reserved, symbol, ws, PResult};
use super::parse_data;

/// Memory region declaration.
///
/// ## `MemoryRegion` Declaration (`.fis`)
///
/// Declares a shared memory region available for mapping into one or more protection domains.
///
/// ```text
/// [High|Low] MemoryRegion name(size [, pageSize] [, physAddr]);
/// ```
///
/// | Parameter  | Type | Required | Description |
/// |------------|------|----------|-------------|
/// | `size`     | hex  | yes      | Total size in bytes; must be a multiple of `pageSize` |
/// | `pageSize` | hex  | no       | `0x1000` (4 KiB, default) or `0x200000` (2 MiB); use `,` to skip and still provide `physAddr` |
/// | `physAddr` | hex  | no       | Fixed physical address for MMIO; must be page-aligned |
///
/// ```text
/// MemoryRegion buf(0x1000);                        // 4 KiB, Low
/// High MemoryRegion secret(0x200000, 0x200000);    // 2 MiB large page, High
/// MemoryRegion mmio(0x1000, 0x1000, 0xFE00_0000);  // MMIO at fixed phys addr
/// MemoryRegion dev(0x1000, , 0xFE00_0000);         // skip pageSize (default 4 KiB)
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct MemoryRegionDecl {
    /// Information flow security label (defaults to `Low`).
    pub security_label: SecurityLabel,
    /// Region name (referenced by mappings).
    pub name: String,
    /// Total size in bytes.
    pub size: Address,
    /// Page granularity (defaults to 4KiB).
    pub page_size: PageSize,
    /// Optional fixed physical address for device MMIO.
    pub phys_addr: Option<Address>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// Protection domain declaration.
///
/// ## `ProtectionDomain` Declaration (`.fis`)
///
/// Declares an isolated execution domain (seL4 protection domain).
///
/// ```text
/// ProtectionDomain name(priority [, irq [, budget [, period]]]);
/// ```
///
/// | Parameter  | Type    | Required | Default  | Description |
/// |------------|---------|----------|----------|-------------|
/// | `priority` | decimal | yes      | —        | Scheduling priority, 0–254 |
/// | `irq`      | decimal | no       | none     | Hardware interrupt number |
/// | `budget`   | decimal | no       | 1000     | Scheduling budget in microseconds |
/// | `period`   | decimal | no       | = budget | Scheduling period in microseconds |
///
/// Any parameter except `priority` can be skipped by leaving its position empty
/// (consecutive commas), allowing later parameters to be set without earlier ones:
///
/// ```text
/// ProtectionDomain pd(100);                  // priority only
/// ProtectionDomain driver(200, 33);          // priority + IRQ
/// ProtectionDomain rt(250, 10, 500, 2000);   // all four
/// ProtectionDomain pd(100, , 500);           // skip IRQ, set budget
/// ProtectionDomain pd(100, , , 2000);        // skip IRQ and budget, set period
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct ProtectionDomainDecl {
    /// Protection domain name.
    pub name: String,
    /// Scheduling priority (0–254).
    pub priority: u8,
    /// Optional hardware IRQ number.
    pub irq: Option<u16>,
    /// Per-PD channel id of the IRQ, when declared. Supplied by the
    /// declaration (an optional trailing `.fis` argument today, a `Fire.toml`
    /// field in future) — **not** allocated by the compiler. `None` when the
    /// `.fis` omits it.
    pub irq_id: Option<u32>,
    /// Scheduling budget in microseconds.
    pub budget: u32,
    /// Scheduling period in microseconds.
    pub period: u32,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

/// System composition declaration.
///
/// ## `System` Declaration (`.fis`)
///
/// Lists the protection domains that run in parallel.
/// Every PD name referenced here must be declared with `ProtectionDomain`.
///
/// ```text
/// System = pd1 ||| pd2 ||| pd3;
/// ```
///
/// At least one PD is required. The `|||` operator is the parallel composition operator.
///
/// ```text
/// System = eth_outer ||| dd ||| eth_inner;
/// ```
#[derive(Debug, Clone, Serialize)]
pub struct SystemDecl {
    /// Protection domain names with their byte offsets in the source.
    pub pds: Vec<(String, usize)>,
    /// Byte span of the entire declaration in the source.
    pub span: Range<usize>,
}

impl ProtectionDomainDecl {
    /// Default scheduling budget in microseconds, used when omitted in the `.fis` declaration.
    ///
    /// Period has no fixed default — it defaults to whatever budget is set to.
    pub const DEFAULT_BUDGET: u32 = 1_000;
}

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
                // Optional trailing IRQ channel id: declared, not allocated
                // (a future `Fire.toml` field). `None` when omitted.
                irq_id: opt(preceded((ws, ",", ws), opt(dec_uint::<_, u32, _>))).map(Option::flatten),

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
                parse_data(input).map(Item::Data),
                memory_region_decl(input).map(Item::MemoryRegion),
                protection_domain_decl(input).map(Item::ProtectionDomain),
                parse_channel(input).map(Item::Channel),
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
        // Channel/IRQ ids are left `None` on the endpoints here; they're
        // filled once the AST is clean, by `pass::allocate::allocate_channel_ids`
        // (which runs after resolve/validate/typecheck).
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
