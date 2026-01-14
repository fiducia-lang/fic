#![allow(nonstandard_style)]
// Generated from Fiducia.g4 by ANTLR 4.13.2
use super::fiducia::*;
use antlr4rust::tree::{ParseTreeVisitor, ParseTreeVisitorCompat};

/**
 * This interface defines a complete generic visitor for a parse tree produced
 * by {@link Fiducia}.
 */
pub trait FiduciaVisitor<'input>: ParseTreeVisitor<'input, FiduciaContextType> {
    /**
     * Visit a parse tree produced by {@link Fiducia#program}.
     * @param ctx the parse tree
     */
    fn visit_program(&mut self, ctx: &ProgramContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#declaration}.
     * @param ctx the parse tree
     */
    fn visit_declaration(&mut self, ctx: &DeclarationContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#memoryRegionDecl}.
     * @param ctx the parse tree
     */
    fn visit_memoryRegionDecl(&mut self, ctx: &MemoryRegionDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#protectionDomainDecl}.
     * @param ctx the parse tree
     */
    fn visit_protectionDomainDecl(&mut self, ctx: &ProtectionDomainDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#systemDecl}.
     * @param ctx the parse tree
     */
    fn visit_systemDecl(&mut self, ctx: &SystemDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#channelDecl}.
     * @param ctx the parse tree
     */
    fn visit_channelDecl(&mut self, ctx: &ChannelDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#syncChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_syncChannelDecl(&mut self, ctx: &SyncChannelDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#asyncUniChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_asyncUniChannelDecl(&mut self, ctx: &AsyncUniChannelDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#asyncBiChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_asyncBiChannelDecl(&mut self, ctx: &AsyncBiChannelDeclContext<'input>) {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#secLabel}.
     * @param ctx the parse tree
     */
    fn visit_secLabel(&mut self, ctx: &SecLabelContext<'input>) {
        self.visit_children(ctx)
    }
}

pub trait FiduciaVisitorCompat<'input>:
    ParseTreeVisitorCompat<'input, Node = FiduciaContextType>
{
    /**
     * Visit a parse tree produced by {@link Fiducia#program}.
     * @param ctx the parse tree
     */
    fn visit_program(&mut self, ctx: &ProgramContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#declaration}.
     * @param ctx the parse tree
     */
    fn visit_declaration(&mut self, ctx: &DeclarationContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#memoryRegionDecl}.
     * @param ctx the parse tree
     */
    fn visit_memoryRegionDecl(&mut self, ctx: &MemoryRegionDeclContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#protectionDomainDecl}.
     * @param ctx the parse tree
     */
    fn visit_protectionDomainDecl(
        &mut self,
        ctx: &ProtectionDomainDeclContext<'input>,
    ) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#systemDecl}.
     * @param ctx the parse tree
     */
    fn visit_systemDecl(&mut self, ctx: &SystemDeclContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#channelDecl}.
     * @param ctx the parse tree
     */
    fn visit_channelDecl(&mut self, ctx: &ChannelDeclContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#syncChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_syncChannelDecl(&mut self, ctx: &SyncChannelDeclContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#asyncUniChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_asyncUniChannelDecl(
        &mut self,
        ctx: &AsyncUniChannelDeclContext<'input>,
    ) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#asyncBiChannelDecl}.
     * @param ctx the parse tree
     */
    fn visit_asyncBiChannelDecl(
        &mut self,
        ctx: &AsyncBiChannelDeclContext<'input>,
    ) -> Self::Return {
        self.visit_children(ctx)
    }

    /**
     * Visit a parse tree produced by {@link Fiducia#secLabel}.
     * @param ctx the parse tree
     */
    fn visit_secLabel(&mut self, ctx: &SecLabelContext<'input>) -> Self::Return {
        self.visit_children(ctx)
    }
}

impl<'input, T> FiduciaVisitor<'input> for T
where
    T: FiduciaVisitorCompat<'input>,
{
    fn visit_program(&mut self, ctx: &ProgramContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_program(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_declaration(&mut self, ctx: &DeclarationContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_declaration(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_memoryRegionDecl(&mut self, ctx: &MemoryRegionDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_memoryRegionDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_protectionDomainDecl(&mut self, ctx: &ProtectionDomainDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_protectionDomainDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_systemDecl(&mut self, ctx: &SystemDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_systemDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_channelDecl(&mut self, ctx: &ChannelDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_channelDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_syncChannelDecl(&mut self, ctx: &SyncChannelDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_syncChannelDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_asyncUniChannelDecl(&mut self, ctx: &AsyncUniChannelDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_asyncUniChannelDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_asyncBiChannelDecl(&mut self, ctx: &AsyncBiChannelDeclContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_asyncBiChannelDecl(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }

    fn visit_secLabel(&mut self, ctx: &SecLabelContext<'input>) {
        let result = <Self as FiduciaVisitorCompat>::visit_secLabel(self, ctx);
        *<Self as ParseTreeVisitorCompat>::temp_result(self) = result;
    }
}
