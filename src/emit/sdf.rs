//! System Description Format (SDF) rendering for `--emit=sdf`.
//!
//! Serializes the real `microkit_tool::sdf::SystemDescription` — the same
//! IR [`crate::codegen::lower`] produces for `--emit=img` — to SDF XML.
//!
//! This module used to define its own duplicate IR (`SDF`, `MemoryRegion`,
//! `Mapping`, `Irq`, `SetVar`, `Channel`, `ProtectionDomain`) with its own
//! lowering pass, kept "in sync" with `codegen::lower` by hand. It had
//! drifted: its `lower()` never populated any setvars at all (not just the
//! less-common kinds — *none*), so `--emit=sdf` silently omitted every
//! `<setvar>`/`setvar_vaddr`/`setvar_size`/`setvar_id` a real build would
//! have. Rather than fix the duplicate, this module now renders the one
//! real IR directly — `codegen::lower` is the single source of truth for
//! AST → Microkit lowering, used by both `--emit=sdf` and `--emit=img`.

use std::fs::File;
use std::io::{BufWriter, Write as IoWrite};

use anyhow::{Context, Result};
use quick_xml::events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;

use microkit_tool::sdf::{
    Channel, ProtectionDomain, SysIrq, SysIrqKind, SysMemoryRegion, SysSetVarKind,
    SystemDescription, PD_DEFAULT_STACK_SIZE,
};
use microkit_tool::sel4::{Arch, ArmRiscvIrqTrigger, Config};

/// A [`Config`] for `--emit=sdf`'s no-SDK path — this is an inspection
/// format, so unlike `--emit=img` it needs no `MICROKIT_SDK`/`--board`.
///
/// `codegen::lower` only ever reads `Config` through `arch`, `hypervisor`,
/// `arm_pa_size_bits`, `num_cores`, and `page_sizes()` (a pure function of
/// `arch`) — see `SysMap::new`'s vaddr-bound check and `ProtectionDomain::
/// new`'s cpu-index/stack-alignment checks (its `smc` check never fires:
/// every fic call site passes `smc: false`). These four values are not
/// per-board data here — they're Microkit *platform* invariants for every
/// `AArch64` board Microkit ships (checked against the real SDK's
/// `gen_config.json` for every board): PDs always run in EL1 under seL4's
/// EL2 hypervisor (`ARM_HYPERVISOR_SUPPORT=true`, `ARM_PA_SIZE_BITS_40=
/// true`), and Microkit doesn't support SMP (`MAX_NUM_NODES=1`). This
/// compiler only targets `AArch64` boards (`qemu_virt_aarch64`/`kria_k26`,
/// see `src/compile.rs`), so this is accurate for every board it supports
/// — not a guess. `--emit=img` still uses the real
/// `Config::from_board_profile` against the user's actual SDK.
///
/// Every other `Config` field is unused by fic's lowering call sites.
pub fn no_sdk_config() -> Config {
    Config {
        arch: Arch::Aarch64,
        word_size: 64,
        minimum_page_size: 0x1000,
        paddr_user_device_top: 0,
        kernel_frame_size: 0x1000,
        init_cnode_bits: 0,
        cap_address_bits: 0,
        fan_out_limit: 0,
        max_num_bootinfo_untypeds: 0,
        hypervisor: true,
        benchmark: false,
        num_cores: 1,
        fpu: true,
        arm_pa_size_bits: Some(40),
        arm_smc: Some(false),
        riscv_pt_levels: None,
        invocations_labels: serde_json::Value::Null,
        object_sizes: None,
        device_regions: None,
        normal_regions: None,
    }
}

/// Render permission bits (`SysMapPerms`) back to their `r`/`w`/`x` string.
fn perms_to_str(perms: u8) -> String {
    let mut s = String::new();
    if perms & 0b1 != 0 {
        s.push('r');
    }
    if perms & 0b10 != 0 {
        s.push('w');
    }
    if perms & 0b100 != 0 {
        s.push('x');
    }
    s
}

fn write_memory_region<W: IoWrite>(writer: &mut Writer<W>, mr: &SysMemoryRegion) -> Result<()> {
    let mut elem = BytesStart::new("memory_region");
    elem.push_attribute(("name", mr.name.as_str()));
    elem.push_attribute(("size", format!("{:#x}", mr.size).as_str()));

    // Only add page_size if not default (4 KiB).
    if mr.page_size_bytes() != 0x1000 {
        elem.push_attribute(("page_size", format!("{:#x}", mr.page_size_bytes()).as_str()));
    }

    if let Some(phys_addr) = mr.paddr() {
        elem.push_attribute(("phys_addr", format!("{phys_addr:#x}").as_str()));
    }

    writer
        .write_event(Event::Empty(elem))
        .context("Failed to write memory_region element")?;

    Ok(())
}

/// Find the setvar symbol (if any) patching a map's vaddr or a map's
/// region's size, by the same value/region-name association `codegen.rs`
/// establishes when it creates the setvar right alongside the map.
fn write_maps<W: IoWrite>(writer: &mut Writer<W>, pd: &ProtectionDomain) -> Result<()> {
    for map in &pd.maps {
        let setvar_vaddr = pd.setvars.iter().find_map(|sv| match &sv.kind {
            SysSetVarKind::Vaddr { address } if *address == map.vaddr => Some(sv.symbol.as_str()),
            _ => None,
        });
        let setvar_size = pd.setvars.iter().find_map(|sv| match &sv.kind {
            SysSetVarKind::Size { mr } if mr == &map.mr => Some(sv.symbol.as_str()),
            _ => None,
        });

        let mut elem = BytesStart::new("map");
        elem.push_attribute(("mr", map.mr.as_str()));
        elem.push_attribute(("vaddr", format!("{:#x}", map.vaddr).as_str()));
        elem.push_attribute(("perms", perms_to_str(map.perms).as_str()));
        elem.push_attribute(("cached", if map.cached { "true" } else { "false" }));

        if let Some(vaddr_var) = setvar_vaddr {
            elem.push_attribute(("setvar_vaddr", vaddr_var));
        }
        if let Some(size_var) = setvar_size {
            elem.push_attribute(("setvar_size", size_var));
        }

        writer
            .write_event(Event::Empty(elem))
            .context("Failed to write map element")?;
    }
    Ok(())
}

/// Write one `<irq>` element. `setvar_id`, if present, patches the ELF
/// symbol named by that setvar with this IRQ's channel/notification id —
/// the SDF schema's *only* way to represent an `Id`-kind setvar for an
/// IRQ (there is no standalone `<setvar>` form for it).
///
/// `fic` only ever produces [`SysIrqKind::Conventional`] (ARM/RISC-V
/// interrupts); the MSI/IOAPIC variants are x86-only and unreachable here.
fn write_irq<W: IoWrite>(
    writer: &mut Writer<W>,
    irq: &SysIrq,
    setvar_id: Option<&str>,
) -> Result<()> {
    let SysIrqKind::Conventional {
        irq: irq_num,
        trigger,
    } = irq.kind
    else {
        unreachable!("fic only lowers ARM/RISC-V conventional IRQs, never MSI/IOAPIC");
    };

    let mut elem = BytesStart::new("irq");
    elem.push_attribute(("irq", irq_num.to_string().as_str()));
    elem.push_attribute(("id", irq.id.to_string().as_str()));

    // Only add trigger if not default (level).
    if trigger != ArmRiscvIrqTrigger::Level {
        elem.push_attribute(("trigger", "edge"));
    }

    if let Some(sv) = setvar_id {
        elem.push_attribute(("setvar_id", sv));
    }

    writer
        .write_event(Event::Empty(elem))
        .context("Failed to write irq element")?;

    Ok(())
}

fn write_protection_domain<W: IoWrite>(
    writer: &mut Writer<W>,
    pd: &ProtectionDomain,
) -> Result<()> {
    let mut elem = BytesStart::new("protection_domain");
    elem.push_attribute(("name", pd.name.as_str()));
    elem.push_attribute(("priority", pd.priority.to_string().as_str()));

    // Only add budget/period if not default (1000).
    if pd.budget != 1000 {
        elem.push_attribute(("budget", pd.budget.to_string().as_str()));
    }
    if pd.period != 1000 {
        elem.push_attribute(("period", pd.period.to_string().as_str()));
    }

    // Only add stack_size if not default.
    if pd.stack_size != PD_DEFAULT_STACK_SIZE {
        elem.push_attribute(("stack_size", format!("{:#x}", pd.stack_size).as_str()));
    }

    writer
        .write_event(Event::Start(elem))
        .context("Failed to write protection_domain start")?;

    // Program image.
    let mut prog = BytesStart::new("program_image");
    prog.push_attribute(("path", pd.program_image.to_string_lossy().as_ref()));
    writer
        .write_event(Event::Empty(prog))
        .context("Failed to write program_image")?;

    // Mappings, each carrying its own setvar_vaddr/setvar_size (if any).
    write_maps(writer, pd)?;

    // IRQs, each carrying its own setvar_id (if any) — matched by the
    // shared per-PD id space (irq slots and channel slots never collide).
    for irq in &pd.irqs {
        let setvar_id = pd.setvars.iter().find_map(|sv| match &sv.kind {
            SysSetVarKind::Id { id } if *id == irq.id => Some(sv.symbol.as_str()),
            _ => None,
        });
        write_irq(writer, irq, setvar_id)?;
    }

    // Paddr setvars are the only kind with a standalone <setvar> form in
    // the SDF schema — Vaddr/Size fold into <map>, Id folds into <irq>/
    // <end>. (X86IoPortAddr/PrefillSize never occur in fic's own output.)
    for var in &pd.setvars {
        if let SysSetVarKind::Paddr { region } = &var.kind {
            let mut sv = BytesStart::new("setvar");
            sv.push_attribute(("symbol", var.symbol.as_str()));
            sv.push_attribute(("region_paddr", region.as_str()));
            writer
                .write_event(Event::Empty(sv))
                .context("Failed to write setvar")?;
        }
    }

    writer
        .write_event(Event::End(BytesEnd::new("protection_domain")))
        .context("Failed to write protection_domain end")?;

    Ok(())
}

fn write_channel<W: IoWrite>(
    writer: &mut Writer<W>,
    ch: &Channel,
    pds: &[ProtectionDomain],
) -> Result<()> {
    writer
        .write_event(Event::Start(BytesStart::new("channel")))
        .context("Failed to write channel start")?;

    for end in [&ch.end_a, &ch.end_b] {
        let pd = &pds[end.pd];
        let setvar_id = pd.setvars.iter().find_map(|sv| match &sv.kind {
            SysSetVarKind::Id { id } if *id == end.id => Some(sv.symbol.as_str()),
            _ => None,
        });

        let mut elem = BytesStart::new("end");
        elem.push_attribute(("pd", pd.name.as_str()));
        elem.push_attribute(("id", end.id.to_string().as_str()));
        if end.pp {
            elem.push_attribute(("pp", "true"));
        }
        if let Some(sv) = setvar_id {
            elem.push_attribute(("setvar_id", sv));
        }

        writer
            .write_event(Event::Empty(elem))
            .context("Failed to write end element")?;
    }

    writer
        .write_event(Event::End(BytesEnd::new("channel")))
        .context("Failed to write channel end")?;

    Ok(())
}

fn to_xml<W: IoWrite>(sdf: &SystemDescription, writer: &mut Writer<W>) -> Result<()> {
    let elem = BytesStart::new("system");
    writer
        .write_event(Event::Start(elem))
        .context("Failed to write system start")?;

    for mr in &sdf.memory_regions {
        write_memory_region(writer, mr)?;
    }

    for pd in &sdf.protection_domains {
        writer
            .write_event(Event::Text(BytesText::from_escaped("\n")))
            .ok();
        write_protection_domain(writer, pd)?;
    }

    for channel in &sdf.channels {
        writer
            .write_event(Event::Text(BytesText::from_escaped("\n")))
            .ok();
        write_channel(writer, channel, &sdf.protection_domains)?;
    }

    writer
        .write_event(Event::End(BytesEnd::new("system")))
        .context("Failed to write system end")?;

    Ok(())
}

/// Write a [`SystemDescription`] to an XML file at the given path.
pub fn write_system_xml(sdf: &SystemDescription, output_path: &str) -> Result<()> {
    let file = File::create(output_path)
        .with_context(|| format!("Failed to create output file: {output_path}"))?;

    let buf_writer = BufWriter::new(file);
    let mut writer = Writer::new_with_indent(buf_writer, b' ', 2);

    writer
        .write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))
        .context("Failed to write XML declaration")?;

    to_xml(sdf, &mut writer)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use microkit_tool::sdf::{CpuCore, SysMemoryRegionKind, SysMemoryRegionPaddr, SysSetVar};
    use microkit_tool::sel4::PageSize;
    use std::io::Cursor;
    use std::path::PathBuf;

    #[test]
    fn test_memory_region_xml() {
        let mr = SysMemoryRegion::new(
            "test_mr".to_string(),
            10 * 0x1000,
            PageSize::Small,
            true,
            SysMemoryRegionPaddr::Specified(0x5b040000),
            SysMemoryRegionKind::User,
        )
        .unwrap();

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        write_memory_region(&mut writer, &mr).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("name=\"test_mr\""));
        assert!(xml.contains("size=\"0x"));
        assert!(xml.contains("phys_addr=\"0x5b040000\""));
    }

    #[test]
    fn test_protection_domain_xml() {
        let pd = ProtectionDomain::new(
            &no_sdk_config(),
            None,
            "test_pd".to_string(),
            100,
            1000,
            1000,
            false,
            PD_DEFAULT_STACK_SIZE,
            false,
            CpuCore(0),
            PathBuf::from("test.elf"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            false,
            None,
        )
        .unwrap();

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        write_protection_domain(&mut writer, &pd).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("name=\"test_pd\""));
        assert!(xml.contains("priority=\"100\""));
        assert!(xml.contains("path=\"test.elf\""));
    }

    #[test]
    fn test_sdf_xml() {
        let mr = SysMemoryRegion::new(
            "mr1".to_string(),
            0x1000,
            PageSize::Small,
            true,
            SysMemoryRegionPaddr::ToolAllocated(None),
            SysMemoryRegionKind::User,
        )
        .unwrap();
        let pd = ProtectionDomain::new(
            &no_sdk_config(),
            None,
            "pd1".to_string(),
            100,
            1000,
            1000,
            false,
            PD_DEFAULT_STACK_SIZE,
            false,
            CpuCore(0),
            PathBuf::from("pd1.elf"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            Vec::new(),
            false,
            None,
        )
        .unwrap();
        let sdf = SystemDescription {
            protection_domains: vec![pd],
            memory_regions: vec![mr],
            channels: Vec::new(),
        };

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        to_xml(&sdf, &mut writer).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("<system>"));
        assert!(xml.contains("<memory_region"));
        assert!(xml.contains("<protection_domain"));
        assert!(xml.contains("</system>"));
    }

    #[test]
    fn irq_setvar_id_matched_by_shared_id_space() {
        let irq = SysIrq {
            id: 3,
            kind: SysIrqKind::Conventional {
                irq: 42,
                trigger: ArmRiscvIrqTrigger::Level,
            },
        };
        let setvars = [SysSetVar {
            symbol: "irq_ch".to_string(),
            kind: SysSetVarKind::Id { id: 3 },
        }];
        let setvar_id = setvars.iter().find_map(|sv| match &sv.kind {
            SysSetVarKind::Id { id } if *id == irq.id => Some(sv.symbol.as_str()),
            _ => None,
        });

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        write_irq(&mut writer, &irq, setvar_id).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("irq=\"42\""));
        assert!(xml.contains("setvar_id=\"irq_ch\""));
    }
}
