
// Generated from grammar/Fiducia.g4 by ANTLR 4.13.2

use antlr4rust::tree::ParseTreeVisitor;
use super::fiducia::*;

// A complete Visitor for a parse tree produced by Fiducia.

pub trait FiduciaBaseVisitor<'input>:
    ParseTreeVisitor<'input, FiduciaContextType> {
	// Visit a parse tree produced by Fiducia#program.
	fn visit_program(&mut self, ctx: &ProgramContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#declaration.
	fn visit_declaration(&mut self, ctx: &DeclarationContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#memoryRegionDecl.
	fn visit_memoryregiondecl(&mut self, ctx: &MemoryRegionDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#protectionDomainDecl.
	fn visit_protectiondomaindecl(&mut self, ctx: &ProtectionDomainDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#systemDecl.
	fn visit_systemdecl(&mut self, ctx: &SystemDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#channelDecl.
	fn visit_channeldecl(&mut self, ctx: &ChannelDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#syncChannelDecl.
	fn visit_syncchanneldecl(&mut self, ctx: &SyncChannelDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#asyncChannelDecl.
	fn visit_asyncchanneldecl(&mut self, ctx: &AsyncChannelDeclContext<'input>) {
            self.visit_children(ctx)
        }

	// Visit a parse tree produced by Fiducia#secLabel.
	fn visit_seclabel(&mut self, ctx: &SecLabelContext<'input>) {
            self.visit_children(ctx)
        }

}