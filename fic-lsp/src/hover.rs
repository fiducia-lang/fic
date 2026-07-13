//! Hover support for the Fiducia language server (#272).
//!
//! Resolves the byte offset under the cursor against the already-parsed
//! `System`/`PdProgram`s: reference sites (channel endpoints, `System = ...`
//! PD lists, a mapping's memory-region argument) resolve to the *referenced*
//! declaration's info; anywhere else inside a declaration's own span shows
//! that declaration's own info. Returns `None` for anything else (keywords,
//! whitespace, punctuation) — no hover shown.

use std::fmt::Write as _;
use std::ops::Range;

use fic::ast::{
    ChannelDecl, ConstDecl, MappingDecl, MemoryRegionDecl, PdProgram, ProtectionDomainDecl,
    StructDecl, System,
};

fn contains(span: &Range<usize>, offset: usize) -> bool {
    span.start <= offset && offset < span.end
}

fn describe_mr(mr: &MemoryRegionDecl) -> String {
    let mut s = format!(
        "**MemoryRegion** `{}`\n\nsecurity: `{}`, size: `{:#x}`, page size: `{}`",
        mr.name, mr.security_label, mr.size, mr.page_size
    );
    if let Some(phys) = &mr.phys_addr {
        let _ = write!(s, ", phys addr: `{phys:#x}`");
    }
    s
}

fn describe_pd(pd: &ProtectionDomainDecl) -> String {
    let mut s = format!(
        "**ProtectionDomain** `{}`\n\npriority: `{}`, budget: `{}`us, period: `{}`us",
        pd.name, pd.priority, pd.budget, pd.period
    );
    if let Some(irq) = pd.irq {
        let _ = write!(s, ", irq: `{irq}`");
    }
    s
}

fn describe_channel(ch: &ChannelDecl) -> String {
    format!(
        "**Chan** `{}`\n\nkind: `{}`, {} → {}",
        ch.name, ch.kind, ch.sender, ch.receiver
    )
}

fn describe_struct(s: &StructDecl) -> String {
    let fields: Vec<String> = s
        .fields
        .iter()
        .map(|f| format!("{}: {}", f.name, f.ty))
        .collect();
    format!("**struct** `{}`\n\n{}", s.name, fields.join("; "))
}

fn describe_const(c: &ConstDecl) -> String {
    format!("**const** `{}`: `{}`", c.name, c.ty)
}

fn describe_mapping(m: &MappingDecl) -> String {
    format!(
        "**Mapping** `{}`\n\nregion: `{}`, security: `{}`, perms: `{}`, cached: `{}`",
        m.name,
        m.mem_region,
        m.security_label,
        m.perms.as_str(),
        m.cached
    )
}

/// Resolve hover info for a byte `offset` in the file named `filename`.
///
/// `filename` must match either `system.filename` (a `.fis` file) or one of
/// `programs`' `program.filename` (a `.fi` file).
pub fn hover_at(
    system: &System,
    programs: &[PdProgram],
    filename: &str,
    offset: usize,
) -> Option<String> {
    if filename == system.filename {
        return hover_in_system(system, offset);
    }
    let pd = programs.iter().find(|p| p.program.filename == filename)?;
    hover_in_program(system, pd, offset)
}

fn find_pd<'s>(system: &'s System, name: &str) -> Option<&'s ProtectionDomainDecl> {
    system.protection_domains.iter().find(|pd| pd.name == name)
}

fn find_mr<'s>(system: &'s System, name: &str) -> Option<&'s MemoryRegionDecl> {
    system.memory_regions.iter().find(|mr| mr.name == name)
}

fn hover_in_system(system: &System, offset: usize) -> Option<String> {
    // Reference sites resolve to the referenced declaration first.
    for ch in &system.channels {
        if contains(
            &(ch.sender_offset..ch.sender_offset + ch.sender.len()),
            offset,
        ) {
            return find_pd(system, &ch.sender).map(describe_pd);
        }
        if contains(
            &(ch.receiver_offset..ch.receiver_offset + ch.receiver.len()),
            offset,
        ) {
            return find_pd(system, &ch.receiver).map(describe_pd);
        }
    }
    if let Some(sys) = &system.system {
        for (name, sys_offset) in &sys.pds {
            if contains(&(*sys_offset..*sys_offset + name.len()), offset) {
                return find_pd(system, name).map(describe_pd);
            }
        }
    }

    // Otherwise, self-describe the smallest containing declaration.
    for mr in &system.memory_regions {
        if contains(&mr.span, offset) {
            return Some(describe_mr(mr));
        }
    }
    for pd in &system.protection_domains {
        if contains(&pd.span, offset) {
            return Some(describe_pd(pd));
        }
    }
    for ch in &system.channels {
        if contains(&ch.span, offset) {
            return Some(describe_channel(ch));
        }
    }
    for s in &system.structs {
        if contains(&s.span, offset) {
            return Some(describe_struct(s));
        }
    }
    for c in &system.consts {
        if contains(&c.span, offset) {
            return Some(describe_const(c));
        }
    }
    None
}

fn hover_in_program(system: &System, pd: &PdProgram, offset: usize) -> Option<String> {
    for mapping in &pd.program.mappings {
        if contains(
            &(mapping.mem_region_offset..mapping.mem_region_offset + mapping.mem_region.len()),
            offset,
        ) {
            return find_mr(system, &mapping.mem_region).map(describe_mr);
        }
        if contains(&mapping.span, offset) {
            return Some(describe_mapping(mapping));
        }
    }
    for s in &pd.program.structs {
        if contains(&s.span, offset) {
            return Some(describe_struct(s));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use fic::parser::{parse_program, parse_system};

    fn sys(src: &str) -> System {
        let mut system = parse_system(src).unwrap();
        system.filename = "test.fis".into();
        system
    }

    fn pd(src: &str, name: &str) -> PdProgram {
        let mut prog = parse_program(src).unwrap();
        prog.filename = "test.fi".into();
        PdProgram {
            pd_name: name.into(),
            program: prog,
        }
    }

    #[test]
    fn test_hover_on_mr_declaration_self_describes() {
        let system = sys("MemoryRegion mr(0x1000);");
        // offset inside "MemoryRegion" keyword span (within decl span)
        let offset = 2;
        let hover = hover_at(&system, &[], "test.fis", offset).unwrap();
        assert!(hover.contains("MemoryRegion"));
        assert!(hover.contains("mr"));
    }

    #[test]
    fn test_hover_on_channel_sender_resolves_to_pd() {
        let src = "ProtectionDomain pd1(100);\nProtectionDomain pd2(200);\nChan ch = pd1 <-> pd2;";
        let system = sys(src);
        let sender_offset = src.find("pd1 <->").unwrap();
        let hover = hover_at(&system, &[], "test.fis", sender_offset).unwrap();
        assert!(hover.contains("ProtectionDomain"));
        assert!(hover.contains("priority: `100`"));
    }

    #[test]
    fn test_hover_on_system_pd_ref_resolves_to_pd() {
        let src = "ProtectionDomain pd1(100);\nSystem = pd1;";
        let system = sys(src);
        let ref_offset = src.rfind("pd1").unwrap();
        let hover = hover_at(&system, &[], "test.fis", ref_offset).unwrap();
        assert!(hover.contains("priority: `100`"));
    }

    #[test]
    fn test_hover_on_mapping_mem_region_resolves_to_mr() {
        let system = sys("High MemoryRegion mr(0x1000);");
        let program = pd(r#"Mapping m(mr, "rw");"#, "pd1");
        let offset = program.program.mappings[0].mem_region_offset;
        let hover = hover_at(&system, std::slice::from_ref(&program), "test.fi", offset).unwrap();
        assert!(hover.contains("MemoryRegion"));
        assert!(hover.contains("High"));
    }

    #[test]
    fn test_hover_returns_none_outside_any_span() {
        let system = sys("MemoryRegion mr(0x1000);\n\n\n");
        assert!(hover_at(&system, &[], "test.fis", 30).is_none());
    }

    #[test]
    fn test_hover_returns_none_for_unknown_filename() {
        let system = sys("MemoryRegion mr(0x1000);");
        assert!(hover_at(&system, &[], "other.fis", 2).is_none());
    }
}
