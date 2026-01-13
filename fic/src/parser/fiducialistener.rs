#![allow(nonstandard_style)]
// Generated from grammar/Fiducia.g4 by ANTLR 4.13.2
use antlr4rust::tree::ParseTreeListener;
use super::fiduciaparser::*;

pub trait FiduciaListener<'input> : ParseTreeListener<'input,FiduciaParserContextType>{
/**
 * Enter a parse tree produced by {@link FiduciaParser#program}.
 * @param ctx the parse tree
 */
fn enter_program(&mut self, _ctx: &ProgramContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#program}.
 * @param ctx the parse tree
 */
fn exit_program(&mut self, _ctx: &ProgramContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#declaration}.
 * @param ctx the parse tree
 */
fn enter_declaration(&mut self, _ctx: &DeclarationContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#declaration}.
 * @param ctx the parse tree
 */
fn exit_declaration(&mut self, _ctx: &DeclarationContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#memoryRegionDecl}.
 * @param ctx the parse tree
 */
fn enter_memoryRegionDecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#memoryRegionDecl}.
 * @param ctx the parse tree
 */
fn exit_memoryRegionDecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#protectionDomainDecl}.
 * @param ctx the parse tree
 */
fn enter_protectionDomainDecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#protectionDomainDecl}.
 * @param ctx the parse tree
 */
fn exit_protectionDomainDecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#systemDecl}.
 * @param ctx the parse tree
 */
fn enter_systemDecl(&mut self, _ctx: &SystemDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#systemDecl}.
 * @param ctx the parse tree
 */
fn exit_systemDecl(&mut self, _ctx: &SystemDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#channelDecl}.
 * @param ctx the parse tree
 */
fn enter_channelDecl(&mut self, _ctx: &ChannelDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#channelDecl}.
 * @param ctx the parse tree
 */
fn exit_channelDecl(&mut self, _ctx: &ChannelDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#syncChannelDecl}.
 * @param ctx the parse tree
 */
fn enter_syncChannelDecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#syncChannelDecl}.
 * @param ctx the parse tree
 */
fn exit_syncChannelDecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#asyncChannelDecl}.
 * @param ctx the parse tree
 */
fn enter_asyncChannelDecl(&mut self, _ctx: &AsyncChannelDeclContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#asyncChannelDecl}.
 * @param ctx the parse tree
 */
fn exit_asyncChannelDecl(&mut self, _ctx: &AsyncChannelDeclContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#secLabel}.
 * @param ctx the parse tree
 */
fn enter_secLabel(&mut self, _ctx: &SecLabelContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#secLabel}.
 * @param ctx the parse tree
 */
fn exit_secLabel(&mut self, _ctx: &SecLabelContext<'input>) { }
/**
 * Enter a parse tree produced by {@link FiduciaParser#bools}.
 * @param ctx the parse tree
 */
fn enter_bools(&mut self, _ctx: &BoolsContext<'input>) { }
/**
 * Exit a parse tree produced by {@link FiduciaParser#bools}.
 * @param ctx the parse tree
 */
fn exit_bools(&mut self, _ctx: &BoolsContext<'input>) { }

}

antlr4rust::coerce_from!{ 'input : FiduciaListener<'input> }


