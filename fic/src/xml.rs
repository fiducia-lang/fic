//! XML generation for the seL4 Microkit System Description Format (SDF).
//!
//! Serializes [`SDF`] IR types to the XML format expected by the Microkit tool.

use crate::sdf::*;
use crate::parser::datatypes::PageSize;
use anyhow::{Context, Result};
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::Writer;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Write as IoWrite};

/// Trait for converting an IR type to its XML representation.
pub trait ToXml {
    /// Write this value as XML elements into the given writer.
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()>;
}

impl ToXml for MemoryRegion {
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()> {
        let mut elem = BytesStart::new("memory_region");
        elem.push_attribute(("name", self.name.as_str()));
        elem.push_attribute(("size", format!("{:#x}", self.size()).as_str()));

        // Only add page_size if not default (4KB)
        if self.page_size != PageSize::Small {
            elem.push_attribute((
                "page_size",
                format!("{:#x}", self.page_size.value()).as_str(),
            ));
        }

        if let Some(phys_addr) = self.phys_addr {
            elem.push_attribute(("phys_addr", format!("{phys_addr:#x}").as_str()));
        }

        writer
            .write_event(Event::Empty(elem))
            .context("Failed to write memory_region element")?;

        Ok(())
    }
}

impl Mapping {
    /// Write this mapping as XML, optionally including setvar attributes.
    pub fn to_xml_with_setvars<W: IoWrite>(
        &self,
        writer: &mut Writer<W>,
        setvar_vaddr: Option<&str>,
        setvar_size: Option<&str>,
    ) -> Result<()> {
        let mut elem = BytesStart::new("map");
        elem.push_attribute(("mr", self.mr.as_str()));
        elem.push_attribute(("vaddr", format!("{:#x}", self.vaddr).as_str()));
        elem.push_attribute(("perms", self.perms.as_str()));
        elem.push_attribute(("cached", if self.cached { "true" } else { "false" }));

        if let Some(vaddr_var) = setvar_vaddr {
            elem.push_attribute(("setvar_vaddr", vaddr_var));
        }

        if let Some(size_var) = setvar_size {
            elem.push_attribute(("setvar_size", size_var));
        }

        writer
            .write_event(Event::Empty(elem))
            .context("Failed to write map element")?;

        Ok(())
    }
}

impl ToXml for Irq {
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()> {
        let mut elem = BytesStart::new("irq");
        elem.push_attribute(("irq", self.irq.to_string().as_str()));
        elem.push_attribute(("id", self.id.to_string().as_str()));

        // Only add trigger if not default (level)
        if self.trigger != IrqTrigger::Level {
            let trigger_str = match self.trigger {
                IrqTrigger::Edge => "edge",
                IrqTrigger::Level => "level",
            };
            elem.push_attribute(("trigger", trigger_str));
        }

        writer
            .write_event(Event::Empty(elem))
            .context("Failed to write irq element")?;

        Ok(())
    }
}

impl ToXml for Channel {
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()> {
        let elem = BytesStart::new("channel");

        // End A
        writer
            .write_event(Event::Start(elem))
            .context("Failed to write channel start")?;

        let mut end_a = BytesStart::new("end");
        end_a.push_attribute(("pd", self.end_a.pd.as_str()));
        end_a.push_attribute(("id", self.end_a.id.to_string().as_str()));
        if self.end_a.pp {
            end_a.push_attribute(("pp", "true"));
        }
        writer
            .write_event(Event::Empty(end_a))
            .context("Failed to write end element")?;

        // End B
        let mut end_b = BytesStart::new("end");
        end_b.push_attribute(("pd", self.end_b.pd.as_str()));
        end_b.push_attribute(("id", self.end_b.id.to_string().as_str()));
        if self.end_b.pp {
            end_b.push_attribute(("pp", "true"));
        }
        writer
            .write_event(Event::Empty(end_b))
            .context("Failed to write end element")?;

        writer
            .write_event(Event::End(BytesEnd::new("channel")))
            .context("Failed to write channel end")?;

        Ok(())
    }
}

impl ToXml for ProtectionDomain {
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()> {
        let mut elem = BytesStart::new("protection_domain");
        elem.push_attribute(("name", self.name.as_str()));
        elem.push_attribute(("priority", self.priority.to_string().as_str()));

        // Only add budget/period if not default (1000)
        if self.budget != 1000 {
            elem.push_attribute(("budget", self.budget.to_string().as_str()));
        }

        if self.period != 1000 {
            elem.push_attribute(("period", self.period.to_string().as_str()));
        }

        // Only add stack_size if not default (4096)
        if self.stack_size != 4096 {
            elem.push_attribute(("stack_size", format!("{:#x}", self.stack_size).as_str()));
        }

        writer
            .write_event(Event::Start(elem))
            .context("Failed to write protection_domain start")?;

        // Program image
        let mut prog = BytesStart::new("program_image");
        prog.push_attribute(("path", self.program_image.as_str()));
        writer
            .write_event(Event::Empty(prog))
            .context("Failed to write program_image")?;

        // Build setvar lookup by memory region
        let mut vars_by_mr: HashMap<String, HashMap<VarKind, String>> = HashMap::new();
        for var in &self.setvars {
            vars_by_mr
                .entry(var.mr.clone())
                .or_default()
                .insert(var.kind, var.symbol.clone());
        }

        // Mappings with setvar attributes
        for mapping in &self.maps {
            let setvar_vaddr = vars_by_mr
                .get(&mapping.mr)
                .and_then(|m| m.get(&VarKind::VAddr))
                .map(std::string::String::as_str);

            let setvar_size = vars_by_mr
                .get(&mapping.mr)
                .and_then(|m| m.get(&VarKind::Size))
                .map(std::string::String::as_str);

            mapping.to_xml_with_setvars(writer, setvar_vaddr, setvar_size)?;
        }

        // IRQs
        for irq in &self.irqs {
            irq.to_xml(writer)?;
        }

        // PADDR setvars (separate elements)
        for var in &self.setvars {
            if var.kind == VarKind::PAddr {
                let mut sv = BytesStart::new("setvar");
                sv.push_attribute(("symbol", var.symbol.as_str()));
                sv.push_attribute(("region_paddr", var.mr.as_str()));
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
}

impl ToXml for SDF {
    fn to_xml<W: IoWrite>(&self, writer: &mut Writer<W>) -> Result<()> {
        let elem = BytesStart::new("system");
        writer
            .write_event(Event::Start(elem))
            .context("Failed to write system start")?;

        // Memory regions
        for mr in &self.memory_regions {
            mr.to_xml(writer)?;
        }

        // Protection domains
        for pd in &self.protection_domains {
            // Add newline before each PD for readability
            writer
                .write_event(Event::Text(BytesText::from_escaped("\n")))
                .ok();
            pd.to_xml(writer)?;
        }

        // Channels
        for channel in &self.channels {
            writer
                .write_event(Event::Text(BytesText::from_escaped("\n")))
                .ok();
            channel.to_xml(writer)?;
        }

        writer
            .write_event(Event::End(BytesEnd::new("system")))
            .context("Failed to write system end")?;

        Ok(())
    }
}

/// Write an [`SDF`] to an XML file at the given path.
pub fn write_system_xml(sdf: &SDF, output_path: &str) -> Result<()> {
    let file = File::create(output_path)
        .with_context(|| format!("Failed to create output file: {output_path}"))?;

    let buf_writer = BufWriter::new(file);
    let mut writer = Writer::new_with_indent(buf_writer, b' ', 2);

    // Write XML declaration
    writer
        .write_event(Event::Decl(quick_xml::events::BytesDecl::new(
            "1.0",
            Some("UTF-8"),
            None,
        )))
        .context("Failed to write XML declaration")?;

    sdf.to_xml(&mut writer)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_memory_region_xml() {
        let mr = MemoryRegion::new(
            "test_mr".to_string(),
            10,
            PageSize::Small,
            Some(0x5b040000),
        );

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        mr.to_xml(&mut writer).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("name=\"test_mr\""));
        assert!(xml.contains("size=\"0x"));
        assert!(xml.contains("phys_addr=\"0x5b040000\""));
    }

    #[test]
    fn test_protection_domain_xml() {
        let pd = ProtectionDomain::new(
            "test_pd".to_string(),
            100,
            "test.elf".to_string(),
            1000,
            1000,
        );

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        pd.to_xml(&mut writer).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("name=\"test_pd\""));
        assert!(xml.contains("priority=\"100\""));
        assert!(xml.contains("path=\"test.elf\""));
    }

    #[test]
    fn test_sdf_xml() {
        let mut sdf = SDF::new();
        sdf.memory_regions.push(MemoryRegion::new(
            "mr1".to_string(),
            1,
            PageSize::Small,
            None,
        ));
        sdf.protection_domains.push(ProtectionDomain::new(
            "pd1".to_string(),
            100,
            "pd1.elf".to_string(),
            1000,
            1000,
        ));

        let mut buffer = Vec::new();
        let mut writer = Writer::new_with_indent(Cursor::new(&mut buffer), b' ', 2);
        sdf.to_xml(&mut writer).unwrap();

        let xml = String::from_utf8(buffer).unwrap();
        assert!(xml.contains("<system>"));
        assert!(xml.contains("<memory_region"));
        assert!(xml.contains("<protection_domain"));
        assert!(xml.contains("</system>"));
    }
}
