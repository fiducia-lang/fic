//! Lowering pass - converts parse tree to System IR

use crate::allocator::ChannelIdAllocator;
use crate::parser::*;
use crate::sdf::*;
use antlr4rust::token::Token;
use antlr4rust::tree::{ParseTree, ParseTreeListener};
use std::collections::HashMap;
use std::ops::Deref;

pub struct LoweringPass {
    pub system: System,
    memory_regions: HashMap<String, usize>, // name -> index in system.memory_regions
    protection_domains: HashMap<String, usize>, // name -> index in system.protection_domains
    channel_id_allocator: ChannelIdAllocator,
}

impl LoweringPass {
    pub fn new() -> Self {
        Self {
            system: System::new(),
            memory_regions: HashMap::new(),
            protection_domains: HashMap::new(),
            channel_id_allocator: ChannelIdAllocator::new(),
        }
    }

    fn parse_number(text: &str) -> u64 {
        text.replace('_', "").parse().unwrap_or(0)
    }

    fn parse_hex_number(text: &str) -> u64 {
        let clean = text.trim_start_matches("0x").replace('_', "");
        u64::from_str_radix(&clean, 16).unwrap_or(0)
    }
}

impl Default for LoweringPass {
    fn default() -> Self {
        Self::new()
    }
}

impl<'input> ParseTreeListener<'input, FiduciaContextType> for LoweringPass {}

impl<'input> FiduciaListener<'input> for LoweringPass {
    fn exit_memoryRegionDecl(&mut self, ctx: &MemoryRegionDeclContext<'input>) {
        // Get security label
        let sec_label = if let Some(label_ctx) = ctx.secLabel() {
            let label_text = label_ctx.get_text();
            if label_text == "High" {
                SecurityLabel::High
            } else {
                SecurityLabel::Low
            }
        } else {
            SecurityLabel::Low
        };

        // Get name
        let name = ctx.ID().unwrap().get_text();

        // Get page count - access as field via deref
        let ext = ctx.deref();
        let page_count = Self::parse_number(&ext.pageCount.as_ref().unwrap().get_text());

        // Get page size (optional)
        let page_size = if let Some(ref ps_token) = ext.pageSize {
            let ps_text = ps_token.get_text();
            if ps_text.is_empty() {
                PageSize::Small // Default when empty (from double comma)
            } else {
                let value = Self::parse_hex_number(&ps_text);
                PageSize::from_hex(value).unwrap_or(PageSize::Small)
            }
        } else {
            PageSize::Small
        };

        // Get physical address (optional)
        let phys_addr = ext.physAddr.as_ref().and_then(|pa| {
            let pa_text = pa.get_text();
            if pa_text.is_empty() {
                None
            } else {
                Some(Self::parse_hex_number(&pa_text))
            }
        });

        // Create memory region
        let mr = MemoryRegion::new(name.clone(), page_count, page_size, phys_addr, sec_label);

        let idx = self.system.memory_regions.len();
        self.system.memory_regions.push(mr);
        self.memory_regions.insert(name, idx);
    }

    fn exit_protectionDomainDecl(&mut self, ctx: &ProtectionDomainDeclContext<'input>) {
        // Get name
        let name = ctx.ID().unwrap().get_text();

        // Access fields via deref
        let ext = ctx.deref();

        // Get priority
        let priority = Self::parse_number(&ext.priority.as_ref().unwrap().get_text()) as u32;

        // For now, use a placeholder program image since it's not in the grammar
        let program_image = format!("{}.elf", name);

        // Get budget (optional, default 1000)
        let budget = if let Some(b) = &ext.budget {
            Self::parse_number(&b.get_text()) as u32
        } else {
            1000
        };

        // Get period (optional, default to budget)
        let period = if let Some(p) = &ext.period {
            Self::parse_number(&p.get_text()) as u32
        } else {
            budget
        };

        // Create protection domain
        let pd = ProtectionDomain::new(name.clone(), priority, program_image, budget, period);

        let idx = self.system.protection_domains.len();
        self.system.protection_domains.push(pd);
        self.protection_domains.insert(name, idx);
    }

    fn exit_asyncBiChannelDecl(&mut self, ctx: &AsyncBiChannelDeclContext<'input>) {
        // Get IDs: channel name (0), PD A (1), PD B (2)
        let chan_name = ctx
            .ID_all()
            .get(0)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_a_name = ctx
            .ID_all()
            .get(1)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_b_name = ctx
            .ID_all()
            .get(2)
            .map(|id| id.get_text())
            .unwrap_or_default();

        if chan_name.is_empty() || pd_a_name.is_empty() || pd_b_name.is_empty() {
            eprintln!("Warning: Channel declaration is incomplete");
            return;
        }

        // Allocate channel IDs for both PDs
        let id_a = self
            .channel_id_allocator
            .allocate_for_pd(&pd_a_name)
            .unwrap_or(0);
        let id_b = self
            .channel_id_allocator
            .allocate_for_pd(&pd_b_name)
            .unwrap_or(0);

        // Create bidirectional async channel
        let channel = Channel {
            end_a: ChannelEnd {
                pd: pd_a_name,
                id: id_a,
                pp: false,
            },
            end_b: ChannelEnd {
                pd: pd_b_name,
                id: id_b,
                pp: false,
            },
        };

        self.system.channels.push(channel);
    }

    fn exit_asyncUniChannelDecl(&mut self, ctx: &AsyncUniChannelDeclContext<'input>) {
        // Get IDs: channel name (0), PD A (1), PD B (2)
        let chan_name = ctx
            .ID_all()
            .get(0)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_a_name = ctx
            .ID_all()
            .get(1)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_b_name = ctx
            .ID_all()
            .get(2)
            .map(|id| id.get_text())
            .unwrap_or_default();

        if chan_name.is_empty() || pd_a_name.is_empty() || pd_b_name.is_empty() {
            eprintln!("Warning: Channel declaration is incomplete");
            return;
        }

        // Allocate channel IDs for both PDs
        let id_a = self
            .channel_id_allocator
            .allocate_for_pd(&pd_a_name)
            .unwrap_or(0);
        let id_b = self
            .channel_id_allocator
            .allocate_for_pd(&pd_b_name)
            .unwrap_or(0);

        // Create unidirectional async channel
        let channel = Channel {
            end_a: ChannelEnd {
                pd: pd_a_name,
                id: id_a,
                pp: false,
            },
            end_b: ChannelEnd {
                pd: pd_b_name,
                id: id_b,
                pp: false,
            },
        };

        self.system.channels.push(channel);
    }

    fn exit_syncChannelDecl(&mut self, ctx: &SyncChannelDeclContext<'input>) {
        // Get IDs: channel name (0), PD A (1), PD B (2)
        let chan_name = ctx
            .ID_all()
            .get(0)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_a_name = ctx
            .ID_all()
            .get(1)
            .map(|id| id.get_text())
            .unwrap_or_default();
        let pd_b_name = ctx
            .ID_all()
            .get(2)
            .map(|id| id.get_text())
            .unwrap_or_default();

        if chan_name.is_empty() || pd_a_name.is_empty() || pd_b_name.is_empty() {
            eprintln!("Warning: Channel declaration is incomplete");
            return;
        }

        // Allocate channel IDs for both PDs
        let id_a = self
            .channel_id_allocator
            .allocate_for_pd(&pd_a_name)
            .unwrap_or(0);
        let id_b = self
            .channel_id_allocator
            .allocate_for_pd(&pd_b_name)
            .unwrap_or(0);

        // Create channel (for sync channels, mark as protected procedure)
        let channel = Channel {
            end_a: ChannelEnd {
                pd: pd_a_name.clone(),
                id: id_a,
                pp: true, // Sync channels use protected procedures
            },
            end_b: ChannelEnd {
                pd: pd_b_name.clone(),
                id: id_b,
                pp: true,
            },
        };

        self.system.channels.push(channel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use antlr4rust::common_token_stream::CommonTokenStream;
    use antlr4rust::input_stream::InputStream;
    use antlr4rust::tree::ParseTreeWalker;

    #[test]
    fn test_lower_memory_region() {
        let input = "Low MemoryRegion mr1 = new MemoryRegion(10, 0x1000);";

        let input_stream = InputStream::new(input);
        let lexer = FiduciaLexer::new(input_stream);
        let token_stream = CommonTokenStream::new(lexer);
        let mut parser = FiduciaParser::new(token_stream);

        let tree = parser.program().unwrap();
        let lowering = LoweringPass::new();

        let lowering =
            ParseTreeWalker::<FiduciaContextType, _>::walk(Box::new(lowering), &*tree).unwrap();

        assert_eq!(lowering.system.memory_regions.len(), 1);
        assert_eq!(lowering.system.memory_regions[0].name, "mr1");
        assert_eq!(lowering.system.memory_regions[0].page_count, 10);
        assert_eq!(
            lowering.system.memory_regions[0].security_level,
            SecurityLabel::Low
        );
    }

    #[test]
    fn test_lower_protection_domain() {
        let input = "ProtectionDomain pd1 = new ProtectionDomain(100, 1000, 100000);";

        let input_stream = InputStream::new(input);
        let lexer = FiduciaLexer::new(input_stream);
        let token_stream = CommonTokenStream::new(lexer);
        let mut parser = FiduciaParser::new(token_stream);

        let tree = parser.program().unwrap();
        let lowering = LoweringPass::new();

        let lowering =
            ParseTreeWalker::<FiduciaContextType, _>::walk(Box::new(lowering), &*tree).unwrap();

        assert_eq!(lowering.system.protection_domains.len(), 1);
        assert_eq!(lowering.system.protection_domains[0].name, "pd1");
        assert_eq!(lowering.system.protection_domains[0].priority, 100);
        assert_eq!(lowering.system.protection_domains[0].budget, 1000);
        assert_eq!(lowering.system.protection_domains[0].period, 100000);
    }

    #[test]
    fn test_lower_channel() {
        let input = r#"
ProtectionDomain pd1 = new ProtectionDomain(100);
ProtectionDomain pd2 = new ProtectionDomain(200);
Chan ch1 = pd1 <-> pd2;
"#;

        let input_stream = InputStream::new(input);
        let lexer = FiduciaLexer::new(input_stream);
        let token_stream = CommonTokenStream::new(lexer);
        let mut parser = FiduciaParser::new(token_stream);

        let tree = parser.program().unwrap();
        let lowering = LoweringPass::new();

        let lowering =
            ParseTreeWalker::<FiduciaContextType, _>::walk(Box::new(lowering), &*tree).unwrap();

        assert_eq!(lowering.system.protection_domains.len(), 2);
        assert_eq!(lowering.system.channels.len(), 1);
        assert_eq!(lowering.system.channels[0].end_a.pd, "pd1");
        assert_eq!(lowering.system.channels[0].end_b.pd, "pd2");
    }
}
