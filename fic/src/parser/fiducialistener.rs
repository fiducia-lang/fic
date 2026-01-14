#![allow(nonstandard_style)]
// Generated from Fiducia.g4 by ANTLR 4.13.2
use super::fiducia::*;
use antlr4rust::tree::ParseTreeListener;

pub trait FiduciaListener<'input>: ParseTreeListener<'input, FiduciaContextType> {
    /**
     * Enter a parse tree produced by {@link Fiducia#program}.
     * @param ctx the parse tree
     */
    fn enter_program(&mut self, _ctx: &ProgramContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#program}.
     * @param ctx the parse tree
     */
    fn exit_program(&mut self, _ctx: &ProgramContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#declaration}.
     * @param ctx the parse tree
     */
    fn enter_declaration(&mut self, _ctx: &DeclarationContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#declaration}.
     * @param ctx the parse tree
     */
    fn exit_declaration(&mut self, _ctx: &DeclarationContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#memoryRegionDecl}.
     * @param ctx the parse tree
     */
    fn enter_memoryRegionDecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#memoryRegionDecl}.
     * @param ctx the parse tree
     */
    fn exit_memoryRegionDecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#protectionDomainDecl}.
     * @param ctx the parse tree
     */
    fn enter_protectionDomainDecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#protectionDomainDecl}.
     * @param ctx the parse tree
     */
    fn exit_protectionDomainDecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#systemDecl}.
     * @param ctx the parse tree
     */
    fn enter_systemDecl(&mut self, _ctx: &SystemDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#systemDecl}.
     * @param ctx the parse tree
     */
    fn exit_systemDecl(&mut self, _ctx: &SystemDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#channelDecl}.
     * @param ctx the parse tree
     */
    fn enter_channelDecl(&mut self, _ctx: &ChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#channelDecl}.
     * @param ctx the parse tree
     */
    fn exit_channelDecl(&mut self, _ctx: &ChannelDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#syncChannelDecl}.
     * @param ctx the parse tree
     */
    fn enter_syncChannelDecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#syncChannelDecl}.
     * @param ctx the parse tree
     */
    fn exit_syncChannelDecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#asyncUniChannelDecl}.
     * @param ctx the parse tree
     */
    fn enter_asyncUniChannelDecl(&mut self, _ctx: &AsyncUniChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#asyncUniChannelDecl}.
     * @param ctx the parse tree
     */
    fn exit_asyncUniChannelDecl(&mut self, _ctx: &AsyncUniChannelDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#asyncBiChannelDecl}.
     * @param ctx the parse tree
     */
    fn enter_asyncBiChannelDecl(&mut self, _ctx: &AsyncBiChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#asyncBiChannelDecl}.
     * @param ctx the parse tree
     */
    fn exit_asyncBiChannelDecl(&mut self, _ctx: &AsyncBiChannelDeclContext<'input>) {}
    /**
     * Enter a parse tree produced by {@link Fiducia#secLabel}.
     * @param ctx the parse tree
     */
    fn enter_secLabel(&mut self, _ctx: &SecLabelContext<'input>) {}
    /**
     * Exit a parse tree produced by {@link Fiducia#secLabel}.
     * @param ctx the parse tree
     */
    fn exit_secLabel(&mut self, _ctx: &SecLabelContext<'input>) {}
}

antlr4rust::coerce_from! { 'input : FiduciaListener<'input> }
