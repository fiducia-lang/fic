// Generated from grammar/Fiducia.g4 by ANTLR 4.13.2

use super::fiduciaparser::*;
use antlr4rust::tree::ParseTreeListener;

// A complete Visitor for a parse tree produced by FiduciaParser.

pub trait FiduciaBaseListener<'input>:
    ParseTreeListener<'input, FiduciaParserContextType> {

    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_program(&mut self, _ctx: &ProgramContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_program(&mut self, _ctx: &ProgramContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_declaration(&mut self, _ctx: &DeclarationContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_declaration(&mut self, _ctx: &DeclarationContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_memoryregiondecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_memoryregiondecl(&mut self, _ctx: &MemoryRegionDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_protectiondomaindecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_protectiondomaindecl(&mut self, _ctx: &ProtectionDomainDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_systemdecl(&mut self, _ctx: &SystemDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_systemdecl(&mut self, _ctx: &SystemDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_channeldecl(&mut self, _ctx: &ChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_channeldecl(&mut self, _ctx: &ChannelDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_syncchanneldecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_syncchanneldecl(&mut self, _ctx: &SyncChannelDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_asyncchanneldecl(&mut self, _ctx: &AsyncChannelDeclContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_asyncchanneldecl(&mut self, _ctx: &AsyncChannelDeclContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_seclabel(&mut self, _ctx: &SecLabelContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_seclabel(&mut self, _ctx: &SecLabelContext<'input>) {}


    /**
     * Enter a parse tree produced by \{@link FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn enter_bools(&mut self, _ctx: &BoolsContext<'input>) {}
    /**
     * Exit a parse tree produced by \{@link  FiduciaBaseParser#s}.
     * @param ctx the parse tree
     */
    fn exit_bools(&mut self, _ctx: &BoolsContext<'input>) {}


}