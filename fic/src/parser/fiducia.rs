// Generated from Fiducia.g4 by ANTLR 4.13.2
#![allow(dead_code)]
#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]
#![allow(nonstandard_style)]
#![allow(unused_imports)]
#![allow(unused_mut)]
#![allow(unused_braces)]
use super::fiducialistener::*;
use super::fiduciavisitor::*;
use antlr4rust::atn::{ATN, INVALID_ALT};
use antlr4rust::atn_deserializer::ATNDeserializer;
use antlr4rust::dfa::DFA;
use antlr4rust::error_strategy::{DefaultErrorStrategy, ErrorStrategy};
use antlr4rust::errors::*;
use antlr4rust::int_stream::EOF;
use antlr4rust::parser::{BaseParser, Parser, ParserNodeType, ParserRecog};
use antlr4rust::parser_atn_simulator::ParserATNSimulator;
use antlr4rust::parser_rule_context::{cast, cast_mut, BaseParserRuleContext, ParserRuleContext};
use antlr4rust::recognizer::{Actions, Recognizer};
use antlr4rust::rule_context::{BaseRuleContext, CustomRuleContext, RuleContext};
use antlr4rust::token::{OwningToken, Token, TOKEN_EOF};
use antlr4rust::token_factory::{CommonTokenFactory, TokenAware, TokenFactory};
use antlr4rust::token_stream::TokenStream;
use antlr4rust::tree::*;
use antlr4rust::vocabulary::{Vocabulary, VocabularyImpl};
use antlr4rust::PredictionContextCache;
use antlr4rust::TokenSource;

use antlr4rust::lazy_static;
use antlr4rust::{TidAble, TidExt};

use std::any::{Any, TypeId};
use std::borrow::{Borrow, BorrowMut};
use std::cell::RefCell;
use std::convert::TryFrom;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

pub const Fiducia_SYSTEM: i32 = 1;
pub const Fiducia_CHAN: i32 = 2;
pub const Fiducia_SYNC: i32 = 3;
pub const Fiducia_ASYNC: i32 = 4;
pub const Fiducia_HIGH: i32 = 5;
pub const Fiducia_LOW: i32 = 6;
pub const Fiducia_NEW: i32 = 7;
pub const Fiducia_MEMORY_REGION: i32 = 8;
pub const Fiducia_PROTECTION_DOMAIN: i32 = 9;
pub const Fiducia_TRUE: i32 = 10;
pub const Fiducia_FALSE: i32 = 11;
pub const Fiducia_BI_CHAN: i32 = 12;
pub const Fiducia_UNI_CHAN: i32 = 13;
pub const Fiducia_INTERLEAVE: i32 = 14;
pub const Fiducia_AMPERSAND: i32 = 15;
pub const Fiducia_ASTERISK: i32 = 16;
pub const Fiducia_DOT: i32 = 17;
pub const Fiducia_COMMA: i32 = 18;
pub const Fiducia_SEMICOLON: i32 = 19;
pub const Fiducia_EQUALS: i32 = 20;
pub const Fiducia_LPAREN: i32 = 21;
pub const Fiducia_RPAREN: i32 = 22;
pub const Fiducia_LBRACE: i32 = 23;
pub const Fiducia_RBRACE: i32 = 24;
pub const Fiducia_ID: i32 = 25;
pub const Fiducia_HEX_NUMBER: i32 = 26;
pub const Fiducia_NUMBER: i32 = 27;
pub const Fiducia_STRING: i32 = 28;
pub const Fiducia_LINE_COMMENT: i32 = 29;
pub const Fiducia_BLOCK_COMMENT: i32 = 30;
pub const Fiducia_WS: i32 = 31;
pub const Fiducia_EOF: i32 = EOF;
pub const RULE_program: usize = 0;
pub const RULE_declaration: usize = 1;
pub const RULE_memoryRegionDecl: usize = 2;
pub const RULE_protectionDomainDecl: usize = 3;
pub const RULE_systemDecl: usize = 4;
pub const RULE_channelDecl: usize = 5;
pub const RULE_syncChannelDecl: usize = 6;
pub const RULE_asyncUniChannelDecl: usize = 7;
pub const RULE_asyncBiChannelDecl: usize = 8;
pub const RULE_secLabel: usize = 9;
pub const ruleNames: [&'static str; 10] = [
    "program",
    "declaration",
    "memoryRegionDecl",
    "protectionDomainDecl",
    "systemDecl",
    "channelDecl",
    "syncChannelDecl",
    "asyncUniChannelDecl",
    "asyncBiChannelDecl",
    "secLabel",
];

pub const _LITERAL_NAMES: [Option<&'static str>; 25] = [
    None,
    Some("'System'"),
    Some("'Chan'"),
    Some("'Sync'"),
    Some("'Async'"),
    Some("'High'"),
    Some("'Low'"),
    Some("'new'"),
    Some("'MemoryRegion'"),
    Some("'ProtectionDomain'"),
    Some("'true'"),
    Some("'false'"),
    Some("'<->'"),
    Some("'-->'"),
    Some("'|||'"),
    Some("'&'"),
    Some("'*'"),
    Some("'.'"),
    Some("','"),
    Some("';'"),
    Some("'='"),
    Some("'('"),
    Some("')'"),
    Some("'{'"),
    Some("'}'"),
];
pub const _SYMBOLIC_NAMES: [Option<&'static str>; 32] = [
    None,
    Some("SYSTEM"),
    Some("CHAN"),
    Some("SYNC"),
    Some("ASYNC"),
    Some("HIGH"),
    Some("LOW"),
    Some("NEW"),
    Some("MEMORY_REGION"),
    Some("PROTECTION_DOMAIN"),
    Some("TRUE"),
    Some("FALSE"),
    Some("BI_CHAN"),
    Some("UNI_CHAN"),
    Some("INTERLEAVE"),
    Some("AMPERSAND"),
    Some("ASTERISK"),
    Some("DOT"),
    Some("COMMA"),
    Some("SEMICOLON"),
    Some("EQUALS"),
    Some("LPAREN"),
    Some("RPAREN"),
    Some("LBRACE"),
    Some("RBRACE"),
    Some("ID"),
    Some("HEX_NUMBER"),
    Some("NUMBER"),
    Some("STRING"),
    Some("LINE_COMMENT"),
    Some("BLOCK_COMMENT"),
    Some("WS"),
];
lazy_static! {
    static ref _shared_context_cache: Arc<PredictionContextCache> =
        Arc::new(PredictionContextCache::new());
    static ref VOCABULARY: Box<dyn Vocabulary> = Box::new(VocabularyImpl::new(
        _LITERAL_NAMES.iter(),
        _SYMBOLIC_NAMES.iter(),
        None
    ));
}

type BaseParserType<'input, I> = BaseParser<
    'input,
    FiduciaExt<'input>,
    I,
    FiduciaContextType,
    dyn FiduciaListener<'input> + 'input,
>;

type TokenType<'input> = <LocalTokenFactory<'input> as TokenFactory<'input>>::Tok;
pub type LocalTokenFactory<'input> = CommonTokenFactory;

pub type FiduciaTreeWalker<'input, 'a> =
    ParseTreeWalker<'input, 'a, FiduciaContextType, dyn FiduciaListener<'input> + 'a>;

/// Parser for Fiducia grammar
pub struct Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    base: BaseParserType<'input, I>,
    interpreter: Arc<ParserATNSimulator>,
    _shared_context_cache: Box<PredictionContextCache>,
    pub err_handler: Box<dyn ErrorStrategy<'input, BaseParserType<'input, I>>>,
}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn set_error_strategy(
        &mut self,
        strategy: Box<dyn ErrorStrategy<'input, BaseParserType<'input, I>>>,
    ) {
        self.err_handler = strategy
    }

    pub fn with_strategy(
        input: I,
        strategy: Box<dyn ErrorStrategy<'input, BaseParserType<'input, I>>>,
    ) -> Self {
        antlr4rust::recognizer::check_version("0", "5");
        let interpreter = Arc::new(ParserATNSimulator::new(
            _ATN.clone(),
            _decision_to_DFA.clone(),
            _shared_context_cache.clone(),
        ));
        Self {
            base: BaseParser::new_base_parser(
                input,
                Arc::clone(&interpreter),
                FiduciaExt {
                    _pd: Default::default(),
                },
            ),
            interpreter,
            _shared_context_cache: Box::new(PredictionContextCache::new()),
            err_handler: strategy,
        }
    }
}

type DynStrategy<'input, I> = Box<dyn ErrorStrategy<'input, BaseParserType<'input, I>> + 'input>;

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn with_dyn_strategy(input: I) -> Self {
        Self::with_strategy(input, Box::new(DefaultErrorStrategy::new()))
    }
}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn new(input: I) -> Self {
        Self::with_strategy(input, Box::new(DefaultErrorStrategy::new()))
    }
}

/// Trait for monomorphized trait object that corresponds to the nodes of parse tree generated for Fiducia
pub trait FiduciaContext<'input>:
    for<'x> Listenable<dyn FiduciaListener<'input> + 'x>
    + for<'x> Visitable<dyn FiduciaVisitor<'input> + 'x>
    + ParserRuleContext<'input, TF = LocalTokenFactory<'input>, Ctx = FiduciaContextType>
{
}

antlr4rust::coerce_from! { 'input : FiduciaContext<'input> }

impl<'input, 'x, T> VisitableDyn<T> for dyn FiduciaContext<'input> + 'input
where
    T: FiduciaVisitor<'input> + 'x,
{
    fn accept_dyn(&self, visitor: &mut T) {
        self.accept(visitor as &mut (dyn FiduciaVisitor<'input> + 'x))
    }
}

impl<'input> FiduciaContext<'input> for TerminalNode<'input, FiduciaContextType> {}
impl<'input> FiduciaContext<'input> for ErrorNode<'input, FiduciaContextType> {}

antlr4rust::tid! { impl<'input> TidAble<'input> for dyn FiduciaContext<'input> + 'input }

antlr4rust::tid! { impl<'input> TidAble<'input> for dyn FiduciaListener<'input> + 'input }

pub struct FiduciaContextType;
antlr4rust::tid! {FiduciaContextType}

impl<'input> ParserNodeType<'input> for FiduciaContextType {
    type TF = LocalTokenFactory<'input>;
    type Type = dyn FiduciaContext<'input> + 'input;
}

impl<'input, I> Deref for Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    type Target = BaseParserType<'input, I>;

    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

impl<'input, I> DerefMut for Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base
    }
}

pub struct FiduciaExt<'input> {
    _pd: PhantomData<&'input str>,
}

impl<'input> FiduciaExt<'input> {}
antlr4rust::tid! { FiduciaExt<'a> }

impl<'input> TokenAware<'input> for FiduciaExt<'input> {
    type TF = LocalTokenFactory<'input>;
}

impl<'input, I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>>
    ParserRecog<'input, BaseParserType<'input, I>> for FiduciaExt<'input>
{
}

impl<'input, I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>>
    Actions<'input, BaseParserType<'input, I>> for FiduciaExt<'input>
{
    fn get_grammar_file_name(&self) -> &str {
        "Fiducia.g4"
    }

    fn get_rule_names(&self) -> &[&str] {
        &ruleNames
    }

    fn get_vocabulary(&self) -> &dyn Vocabulary {
        &**VOCABULARY
    }
}
//------------------- program ----------------
pub type ProgramContextAll<'input> = ProgramContext<'input>;

pub type ProgramContext<'input> = BaseParserRuleContext<'input, ProgramContextExt<'input>>;

#[derive(Clone)]
pub struct ProgramContextExt<'input> {
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for ProgramContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for ProgramContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_program(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_program(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for ProgramContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_program(self);
    }
}

impl<'input> CustomRuleContext<'input> for ProgramContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_program
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_program }
}
antlr4rust::tid! {ProgramContextExt<'a>}

impl<'input> ProgramContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<ProgramContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            ProgramContextExt { ph: PhantomData },
        ))
    }
}

pub trait ProgramContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<ProgramContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token EOF
    /// Returns `None` if there is no child corresponding to token EOF
    fn EOF(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EOF, 0)
    }
    fn declaration_all(&self) -> Vec<Rc<DeclarationContextAll<'input>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    fn declaration(&self, i: usize) -> Option<Rc<DeclarationContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(i)
    }
}

impl<'input> ProgramContextAttrs<'input> for ProgramContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn program(&mut self) -> Result<Rc<ProgramContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx = ProgramContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog.base.enter_rule(_localctx.clone(), 0, RULE_program);
        let mut _localctx: Rc<ProgramContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(23);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                while (((_la) & !0x3f) == 0 && ((1usize << _la) & 894) != 0) {
                    {
                        {
                            /*InvokeRule declaration*/
                            recog.base.set_state(20);
                            recog.declaration()?;
                        }
                    }
                    recog.base.set_state(25);
                    recog.err_handler.sync(&mut recog.base)?;
                    _la = recog.base.input.la(1);
                }
                recog.base.set_state(26);
                recog
                    .base
                    .match_token(Fiducia_EOF, &mut recog.err_handler)?;
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- declaration ----------------
pub type DeclarationContextAll<'input> = DeclarationContext<'input>;

pub type DeclarationContext<'input> = BaseParserRuleContext<'input, DeclarationContextExt<'input>>;

#[derive(Clone)]
pub struct DeclarationContextExt<'input> {
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for DeclarationContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for DeclarationContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_declaration(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_declaration(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for DeclarationContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_declaration(self);
    }
}

impl<'input> CustomRuleContext<'input> for DeclarationContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_declaration
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_declaration }
}
antlr4rust::tid! {DeclarationContextExt<'a>}

impl<'input> DeclarationContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<DeclarationContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            DeclarationContextExt { ph: PhantomData },
        ))
    }
}

pub trait DeclarationContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<DeclarationContextExt<'input>>
{
    fn memoryRegionDecl(&self) -> Option<Rc<MemoryRegionDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    fn protectionDomainDecl(&self) -> Option<Rc<ProtectionDomainDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    fn channelDecl(&self) -> Option<Rc<ChannelDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    fn systemDecl(&self) -> Option<Rc<SystemDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
}

impl<'input> DeclarationContextAttrs<'input> for DeclarationContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn declaration(&mut self) -> Result<Rc<DeclarationContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx = DeclarationContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 2, RULE_declaration);
        let mut _localctx: Rc<DeclarationContextAll> = _localctx;
        let result: Result<(), ANTLRError> = (|| {
            recog.base.set_state(32);
            recog.err_handler.sync(&mut recog.base)?;
            match recog.base.input.la(1) {
                Fiducia_HIGH | Fiducia_LOW | Fiducia_MEMORY_REGION => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
                    recog.base.enter_outer_alt(None, 1)?;
                    {
                        /*InvokeRule memoryRegionDecl*/
                        recog.base.set_state(28);
                        recog.memoryRegionDecl()?;
                    }
                }

                Fiducia_PROTECTION_DOMAIN => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 2)?;
                    recog.base.enter_outer_alt(None, 2)?;
                    {
                        /*InvokeRule protectionDomainDecl*/
                        recog.base.set_state(29);
                        recog.protectionDomainDecl()?;
                    }
                }

                Fiducia_CHAN | Fiducia_SYNC | Fiducia_ASYNC => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 3)?;
                    recog.base.enter_outer_alt(None, 3)?;
                    {
                        /*InvokeRule channelDecl*/
                        recog.base.set_state(30);
                        recog.channelDecl()?;
                    }
                }

                Fiducia_SYSTEM => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 4)?;
                    recog.base.enter_outer_alt(None, 4)?;
                    {
                        /*InvokeRule systemDecl*/
                        recog.base.set_state(31);
                        recog.systemDecl()?;
                    }
                }

                _ => Err(ANTLRError::NoAltError(NoViableAltError::new(
                    &mut recog.base,
                )))?,
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- memoryRegionDecl ----------------
pub type MemoryRegionDeclContextAll<'input> = MemoryRegionDeclContext<'input>;

pub type MemoryRegionDeclContext<'input> =
    BaseParserRuleContext<'input, MemoryRegionDeclContextExt<'input>>;

#[derive(Clone)]
pub struct MemoryRegionDeclContextExt<'input> {
    pub pageCount: Option<TokenType<'input>>,
    pub pageSize: Option<TokenType<'input>>,
    pub physAddr: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for MemoryRegionDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for MemoryRegionDeclContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_memoryRegionDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_memoryRegionDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for MemoryRegionDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_memoryRegionDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for MemoryRegionDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_memoryRegionDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_memoryRegionDecl }
}
antlr4rust::tid! {MemoryRegionDeclContextExt<'a>}

impl<'input> MemoryRegionDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<MemoryRegionDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            MemoryRegionDeclContextExt {
                pageCount: None,
                pageSize: None,
                physAddr: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait MemoryRegionDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<MemoryRegionDeclContextExt<'input>>
{
    /// Retrieves all `TerminalNode`s corresponding to token MEMORY_REGION in current rule
    fn MEMORY_REGION_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token MEMORY_REGION, starting from 0.
    /// Returns `None` if number of children corresponding to token MEMORY_REGION is less or equal than `i`.
    fn MEMORY_REGION(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_MEMORY_REGION, i)
    }
    /// Retrieves first TerminalNode corresponding to token ID
    /// Returns `None` if there is no child corresponding to token ID
    fn ID(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, 0)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token NEW
    /// Returns `None` if there is no child corresponding to token NEW
    fn NEW(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_NEW, 0)
    }
    /// Retrieves first TerminalNode corresponding to token LPAREN
    /// Returns `None` if there is no child corresponding to token LPAREN
    fn LPAREN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_LPAREN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token RPAREN
    /// Returns `None` if there is no child corresponding to token RPAREN
    fn RPAREN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_RPAREN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
    /// Retrieves first TerminalNode corresponding to token NUMBER
    /// Returns `None` if there is no child corresponding to token NUMBER
    fn NUMBER(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_NUMBER, 0)
    }
    fn secLabel(&self) -> Option<Rc<SecLabelContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token COMMA in current rule
    fn COMMA_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token COMMA, starting from 0.
    /// Returns `None` if number of children corresponding to token COMMA is less or equal than `i`.
    fn COMMA(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_COMMA, i)
    }
    /// Retrieves all `TerminalNode`s corresponding to token HEX_NUMBER in current rule
    fn HEX_NUMBER_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token HEX_NUMBER, starting from 0.
    /// Returns `None` if number of children corresponding to token HEX_NUMBER is less or equal than `i`.
    fn HEX_NUMBER(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_HEX_NUMBER, i)
    }
}

impl<'input> MemoryRegionDeclContextAttrs<'input> for MemoryRegionDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn memoryRegionDecl(
        &mut self,
    ) -> Result<Rc<MemoryRegionDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx =
            MemoryRegionDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 4, RULE_memoryRegionDecl);
        let mut _localctx: Rc<MemoryRegionDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(35);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_HIGH || _la == Fiducia_LOW {
                    {
                        /*InvokeRule secLabel*/
                        recog.base.set_state(34);
                        recog.secLabel()?;
                    }
                }

                recog.base.set_state(37);
                recog
                    .base
                    .match_token(Fiducia_MEMORY_REGION, &mut recog.err_handler)?;

                recog.base.set_state(38);
                recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;

                recog.base.set_state(39);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(40);
                recog
                    .base
                    .match_token(Fiducia_NEW, &mut recog.err_handler)?;

                recog.base.set_state(41);
                recog
                    .base
                    .match_token(Fiducia_MEMORY_REGION, &mut recog.err_handler)?;

                recog.base.set_state(42);
                recog
                    .base
                    .match_token(Fiducia_LPAREN, &mut recog.err_handler)?;

                recog.base.set_state(43);
                let tmp = recog
                    .base
                    .match_token(Fiducia_NUMBER, &mut recog.err_handler)?;
                cast_mut::<_, MemoryRegionDeclContext>(&mut _localctx).pageCount =
                    Some(tmp.clone());

                recog.base.set_state(48);
                recog.err_handler.sync(&mut recog.base)?;
                match recog.interpreter.adaptive_predict(4, &mut recog.base)? {
                    x if x == 1 => {
                        recog.base.set_state(44);
                        recog
                            .base
                            .match_token(Fiducia_COMMA, &mut recog.err_handler)?;

                        recog.base.set_state(46);
                        recog.err_handler.sync(&mut recog.base)?;
                        _la = recog.base.input.la(1);
                        if _la == Fiducia_HEX_NUMBER {
                            {
                                recog.base.set_state(45);
                                let tmp = recog
                                    .base
                                    .match_token(Fiducia_HEX_NUMBER, &mut recog.err_handler)?;
                                cast_mut::<_, MemoryRegionDeclContext>(&mut _localctx).pageSize =
                                    Some(tmp.clone());
                            }
                        }
                    }

                    _ => {}
                }
                recog.base.set_state(54);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_COMMA {
                    {
                        recog.base.set_state(50);
                        recog
                            .base
                            .match_token(Fiducia_COMMA, &mut recog.err_handler)?;

                        recog.base.set_state(52);
                        recog.err_handler.sync(&mut recog.base)?;
                        _la = recog.base.input.la(1);
                        if _la == Fiducia_HEX_NUMBER {
                            {
                                recog.base.set_state(51);
                                let tmp = recog
                                    .base
                                    .match_token(Fiducia_HEX_NUMBER, &mut recog.err_handler)?;
                                cast_mut::<_, MemoryRegionDeclContext>(&mut _localctx).physAddr =
                                    Some(tmp.clone());
                            }
                        }
                    }
                }

                recog.base.set_state(56);
                recog
                    .base
                    .match_token(Fiducia_RPAREN, &mut recog.err_handler)?;

                recog.base.set_state(57);
                recog
                    .base
                    .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- protectionDomainDecl ----------------
pub type ProtectionDomainDeclContextAll<'input> = ProtectionDomainDeclContext<'input>;

pub type ProtectionDomainDeclContext<'input> =
    BaseParserRuleContext<'input, ProtectionDomainDeclContextExt<'input>>;

#[derive(Clone)]
pub struct ProtectionDomainDeclContextExt<'input> {
    pub priority: Option<TokenType<'input>>,
    pub budget: Option<TokenType<'input>>,
    pub period: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for ProtectionDomainDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a>
    for ProtectionDomainDeclContext<'input>
{
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_protectionDomainDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_protectionDomainDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a>
    for ProtectionDomainDeclContext<'input>
{
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_protectionDomainDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for ProtectionDomainDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_protectionDomainDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_protectionDomainDecl }
}
antlr4rust::tid! {ProtectionDomainDeclContextExt<'a>}

impl<'input> ProtectionDomainDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<ProtectionDomainDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            ProtectionDomainDeclContextExt {
                priority: None,
                budget: None,
                period: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait ProtectionDomainDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<ProtectionDomainDeclContextExt<'input>>
{
    /// Retrieves all `TerminalNode`s corresponding to token PROTECTION_DOMAIN in current rule
    fn PROTECTION_DOMAIN_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token PROTECTION_DOMAIN, starting from 0.
    /// Returns `None` if number of children corresponding to token PROTECTION_DOMAIN is less or equal than `i`.
    fn PROTECTION_DOMAIN(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_PROTECTION_DOMAIN, i)
    }
    /// Retrieves first TerminalNode corresponding to token ID
    /// Returns `None` if there is no child corresponding to token ID
    fn ID(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, 0)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token NEW
    /// Returns `None` if there is no child corresponding to token NEW
    fn NEW(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_NEW, 0)
    }
    /// Retrieves first TerminalNode corresponding to token LPAREN
    /// Returns `None` if there is no child corresponding to token LPAREN
    fn LPAREN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_LPAREN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token RPAREN
    /// Returns `None` if there is no child corresponding to token RPAREN
    fn RPAREN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_RPAREN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token NUMBER in current rule
    fn NUMBER_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token NUMBER, starting from 0.
    /// Returns `None` if number of children corresponding to token NUMBER is less or equal than `i`.
    fn NUMBER(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_NUMBER, i)
    }
    /// Retrieves all `TerminalNode`s corresponding to token COMMA in current rule
    fn COMMA_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token COMMA, starting from 0.
    /// Returns `None` if number of children corresponding to token COMMA is less or equal than `i`.
    fn COMMA(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_COMMA, i)
    }
}

impl<'input> ProtectionDomainDeclContextAttrs<'input> for ProtectionDomainDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn protectionDomainDecl(
        &mut self,
    ) -> Result<Rc<ProtectionDomainDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx =
            ProtectionDomainDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 6, RULE_protectionDomainDecl);
        let mut _localctx: Rc<ProtectionDomainDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(59);
                recog
                    .base
                    .match_token(Fiducia_PROTECTION_DOMAIN, &mut recog.err_handler)?;

                recog.base.set_state(60);
                recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;

                recog.base.set_state(61);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(62);
                recog
                    .base
                    .match_token(Fiducia_NEW, &mut recog.err_handler)?;

                recog.base.set_state(63);
                recog
                    .base
                    .match_token(Fiducia_PROTECTION_DOMAIN, &mut recog.err_handler)?;

                recog.base.set_state(64);
                recog
                    .base
                    .match_token(Fiducia_LPAREN, &mut recog.err_handler)?;

                recog.base.set_state(65);
                let tmp = recog
                    .base
                    .match_token(Fiducia_NUMBER, &mut recog.err_handler)?;
                cast_mut::<_, ProtectionDomainDeclContext>(&mut _localctx).priority =
                    Some(tmp.clone());

                recog.base.set_state(70);
                recog.err_handler.sync(&mut recog.base)?;
                match recog.interpreter.adaptive_predict(8, &mut recog.base)? {
                    x if x == 1 => {
                        recog.base.set_state(66);
                        recog
                            .base
                            .match_token(Fiducia_COMMA, &mut recog.err_handler)?;

                        recog.base.set_state(68);
                        recog.err_handler.sync(&mut recog.base)?;
                        _la = recog.base.input.la(1);
                        if _la == Fiducia_NUMBER {
                            {
                                recog.base.set_state(67);
                                let tmp = recog
                                    .base
                                    .match_token(Fiducia_NUMBER, &mut recog.err_handler)?;
                                cast_mut::<_, ProtectionDomainDeclContext>(&mut _localctx).budget =
                                    Some(tmp.clone());
                            }
                        }
                    }

                    _ => {}
                }
                recog.base.set_state(74);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_COMMA {
                    {
                        recog.base.set_state(72);
                        recog
                            .base
                            .match_token(Fiducia_COMMA, &mut recog.err_handler)?;

                        recog.base.set_state(73);
                        let tmp = recog
                            .base
                            .match_token(Fiducia_NUMBER, &mut recog.err_handler)?;
                        cast_mut::<_, ProtectionDomainDeclContext>(&mut _localctx).period =
                            Some(tmp.clone());
                    }
                }

                recog.base.set_state(76);
                recog
                    .base
                    .match_token(Fiducia_RPAREN, &mut recog.err_handler)?;

                recog.base.set_state(77);
                recog
                    .base
                    .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- systemDecl ----------------
pub type SystemDeclContextAll<'input> = SystemDeclContext<'input>;

pub type SystemDeclContext<'input> = BaseParserRuleContext<'input, SystemDeclContextExt<'input>>;

#[derive(Clone)]
pub struct SystemDeclContextExt<'input> {
    pub pdId: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for SystemDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for SystemDeclContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_systemDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_systemDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for SystemDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_systemDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for SystemDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_systemDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_systemDecl }
}
antlr4rust::tid! {SystemDeclContextExt<'a>}

impl<'input> SystemDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<SystemDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            SystemDeclContextExt {
                pdId: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait SystemDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<SystemDeclContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token SYSTEM
    /// Returns `None` if there is no child corresponding to token SYSTEM
    fn SYSTEM(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SYSTEM, 0)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token ID in current rule
    fn ID_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token ID, starting from 0.
    /// Returns `None` if number of children corresponding to token ID is less or equal than `i`.
    fn ID(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, i)
    }
    /// Retrieves all `TerminalNode`s corresponding to token INTERLEAVE in current rule
    fn INTERLEAVE_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token INTERLEAVE, starting from 0.
    /// Returns `None` if number of children corresponding to token INTERLEAVE is less or equal than `i`.
    fn INTERLEAVE(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_INTERLEAVE, i)
    }
}

impl<'input> SystemDeclContextAttrs<'input> for SystemDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn systemDecl(&mut self) -> Result<Rc<SystemDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx = SystemDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog.base.enter_rule(_localctx.clone(), 8, RULE_systemDecl);
        let mut _localctx: Rc<SystemDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(79);
                recog
                    .base
                    .match_token(Fiducia_SYSTEM, &mut recog.err_handler)?;

                recog.base.set_state(80);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(81);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, SystemDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(86);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                while _la == Fiducia_INTERLEAVE {
                    {
                        {
                            recog.base.set_state(82);
                            recog
                                .base
                                .match_token(Fiducia_INTERLEAVE, &mut recog.err_handler)?;

                            recog.base.set_state(83);
                            let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                            cast_mut::<_, SystemDeclContext>(&mut _localctx).pdId =
                                Some(tmp.clone());
                        }
                    }
                    recog.base.set_state(88);
                    recog.err_handler.sync(&mut recog.base)?;
                    _la = recog.base.input.la(1);
                }
                recog.base.set_state(89);
                recog
                    .base
                    .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- channelDecl ----------------
pub type ChannelDeclContextAll<'input> = ChannelDeclContext<'input>;

pub type ChannelDeclContext<'input> = BaseParserRuleContext<'input, ChannelDeclContextExt<'input>>;

#[derive(Clone)]
pub struct ChannelDeclContextExt<'input> {
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for ChannelDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for ChannelDeclContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_channelDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_channelDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for ChannelDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_channelDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for ChannelDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_channelDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_channelDecl }
}
antlr4rust::tid! {ChannelDeclContextExt<'a>}

impl<'input> ChannelDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<ChannelDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            ChannelDeclContextExt { ph: PhantomData },
        ))
    }
}

pub trait ChannelDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<ChannelDeclContextExt<'input>>
{
    fn syncChannelDecl(&self) -> Option<Rc<SyncChannelDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    fn asyncUniChannelDecl(&self) -> Option<Rc<AsyncUniChannelDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
    fn asyncBiChannelDecl(&self) -> Option<Rc<AsyncBiChannelDeclContextAll<'input>>>
    where
        Self: Sized,
    {
        self.child_of_type(0)
    }
}

impl<'input> ChannelDeclContextAttrs<'input> for ChannelDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn channelDecl(&mut self) -> Result<Rc<ChannelDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx = ChannelDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 10, RULE_channelDecl);
        let mut _localctx: Rc<ChannelDeclContextAll> = _localctx;
        let result: Result<(), ANTLRError> = (|| {
            recog.base.set_state(94);
            recog.err_handler.sync(&mut recog.base)?;
            match recog.interpreter.adaptive_predict(11, &mut recog.base)? {
                1 => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
                    recog.base.enter_outer_alt(None, 1)?;
                    {
                        /*InvokeRule syncChannelDecl*/
                        recog.base.set_state(91);
                        recog.syncChannelDecl()?;
                    }
                }
                2 => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 2)?;
                    recog.base.enter_outer_alt(None, 2)?;
                    {
                        /*InvokeRule asyncUniChannelDecl*/
                        recog.base.set_state(92);
                        recog.asyncUniChannelDecl()?;
                    }
                }
                3 => {
                    //recog.base.enter_outer_alt(_localctx.clone(), 3)?;
                    recog.base.enter_outer_alt(None, 3)?;
                    {
                        /*InvokeRule asyncBiChannelDecl*/
                        recog.base.set_state(93);
                        recog.asyncBiChannelDecl()?;
                    }
                }

                _ => {}
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- syncChannelDecl ----------------
pub type SyncChannelDeclContextAll<'input> = SyncChannelDeclContext<'input>;

pub type SyncChannelDeclContext<'input> =
    BaseParserRuleContext<'input, SyncChannelDeclContextExt<'input>>;

#[derive(Clone)]
pub struct SyncChannelDeclContextExt<'input> {
    pub pdId: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for SyncChannelDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for SyncChannelDeclContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_syncChannelDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_syncChannelDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for SyncChannelDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_syncChannelDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for SyncChannelDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_syncChannelDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_syncChannelDecl }
}
antlr4rust::tid! {SyncChannelDeclContextExt<'a>}

impl<'input> SyncChannelDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<SyncChannelDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            SyncChannelDeclContextExt {
                pdId: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait SyncChannelDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<SyncChannelDeclContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token SYNC
    /// Returns `None` if there is no child corresponding to token SYNC
    fn SYNC(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SYNC, 0)
    }
    /// Retrieves first TerminalNode corresponding to token CHAN
    /// Returns `None` if there is no child corresponding to token CHAN
    fn CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_CHAN, 0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token ID in current rule
    fn ID_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token ID, starting from 0.
    /// Returns `None` if number of children corresponding to token ID is less or equal than `i`.
    fn ID(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, i)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token UNI_CHAN
    /// Returns `None` if there is no child corresponding to token UNI_CHAN
    fn UNI_CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_UNI_CHAN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
}

impl<'input> SyncChannelDeclContextAttrs<'input> for SyncChannelDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn syncChannelDecl(&mut self) -> Result<Rc<SyncChannelDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx =
            SyncChannelDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 12, RULE_syncChannelDecl);
        let mut _localctx: Rc<SyncChannelDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(96);
                recog
                    .base
                    .match_token(Fiducia_SYNC, &mut recog.err_handler)?;

                recog.base.set_state(97);
                recog
                    .base
                    .match_token(Fiducia_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(98);
                recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;

                recog.base.set_state(99);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(100);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, SyncChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(101);
                recog
                    .base
                    .match_token(Fiducia_UNI_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(102);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, SyncChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(104);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_SEMICOLON {
                    {
                        recog.base.set_state(103);
                        recog
                            .base
                            .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
                    }
                }
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- asyncUniChannelDecl ----------------
pub type AsyncUniChannelDeclContextAll<'input> = AsyncUniChannelDeclContext<'input>;

pub type AsyncUniChannelDeclContext<'input> =
    BaseParserRuleContext<'input, AsyncUniChannelDeclContextExt<'input>>;

#[derive(Clone)]
pub struct AsyncUniChannelDeclContextExt<'input> {
    pub pdId: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for AsyncUniChannelDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a>
    for AsyncUniChannelDeclContext<'input>
{
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_asyncUniChannelDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_asyncUniChannelDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for AsyncUniChannelDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_asyncUniChannelDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for AsyncUniChannelDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_asyncUniChannelDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_asyncUniChannelDecl }
}
antlr4rust::tid! {AsyncUniChannelDeclContextExt<'a>}

impl<'input> AsyncUniChannelDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<AsyncUniChannelDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            AsyncUniChannelDeclContextExt {
                pdId: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait AsyncUniChannelDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<AsyncUniChannelDeclContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token CHAN
    /// Returns `None` if there is no child corresponding to token CHAN
    fn CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_CHAN, 0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token ID in current rule
    fn ID_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token ID, starting from 0.
    /// Returns `None` if number of children corresponding to token ID is less or equal than `i`.
    fn ID(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, i)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token UNI_CHAN
    /// Returns `None` if there is no child corresponding to token UNI_CHAN
    fn UNI_CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_UNI_CHAN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token ASYNC
    /// Returns `None` if there is no child corresponding to token ASYNC
    fn ASYNC(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ASYNC, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
}

impl<'input> AsyncUniChannelDeclContextAttrs<'input> for AsyncUniChannelDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn asyncUniChannelDecl(
        &mut self,
    ) -> Result<Rc<AsyncUniChannelDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx =
            AsyncUniChannelDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 14, RULE_asyncUniChannelDecl);
        let mut _localctx: Rc<AsyncUniChannelDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(107);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_ASYNC {
                    {
                        recog.base.set_state(106);
                        recog
                            .base
                            .match_token(Fiducia_ASYNC, &mut recog.err_handler)?;
                    }
                }

                recog.base.set_state(109);
                recog
                    .base
                    .match_token(Fiducia_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(110);
                recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;

                recog.base.set_state(111);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(112);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, AsyncUniChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(113);
                recog
                    .base
                    .match_token(Fiducia_UNI_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(114);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, AsyncUniChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(116);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_SEMICOLON {
                    {
                        recog.base.set_state(115);
                        recog
                            .base
                            .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
                    }
                }
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- asyncBiChannelDecl ----------------
pub type AsyncBiChannelDeclContextAll<'input> = AsyncBiChannelDeclContext<'input>;

pub type AsyncBiChannelDeclContext<'input> =
    BaseParserRuleContext<'input, AsyncBiChannelDeclContextExt<'input>>;

#[derive(Clone)]
pub struct AsyncBiChannelDeclContextExt<'input> {
    pub pdId: Option<TokenType<'input>>,
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for AsyncBiChannelDeclContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a>
    for AsyncBiChannelDeclContext<'input>
{
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_asyncBiChannelDecl(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_asyncBiChannelDecl(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for AsyncBiChannelDeclContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_asyncBiChannelDecl(self);
    }
}

impl<'input> CustomRuleContext<'input> for AsyncBiChannelDeclContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_asyncBiChannelDecl
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_asyncBiChannelDecl }
}
antlr4rust::tid! {AsyncBiChannelDeclContextExt<'a>}

impl<'input> AsyncBiChannelDeclContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<AsyncBiChannelDeclContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            AsyncBiChannelDeclContextExt {
                pdId: None,

                ph: PhantomData,
            },
        ))
    }
}

pub trait AsyncBiChannelDeclContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<AsyncBiChannelDeclContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token CHAN
    /// Returns `None` if there is no child corresponding to token CHAN
    fn CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_CHAN, 0)
    }
    /// Retrieves all `TerminalNode`s corresponding to token ID in current rule
    fn ID_all(&self) -> Vec<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.children_of_type()
    }
    /// Retrieves 'i's TerminalNode corresponding to token ID, starting from 0.
    /// Returns `None` if number of children corresponding to token ID is less or equal than `i`.
    fn ID(&self, i: usize) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ID, i)
    }
    /// Retrieves first TerminalNode corresponding to token EQUALS
    /// Returns `None` if there is no child corresponding to token EQUALS
    fn EQUALS(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_EQUALS, 0)
    }
    /// Retrieves first TerminalNode corresponding to token BI_CHAN
    /// Returns `None` if there is no child corresponding to token BI_CHAN
    fn BI_CHAN(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_BI_CHAN, 0)
    }
    /// Retrieves first TerminalNode corresponding to token ASYNC
    /// Returns `None` if there is no child corresponding to token ASYNC
    fn ASYNC(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_ASYNC, 0)
    }
    /// Retrieves first TerminalNode corresponding to token SEMICOLON
    /// Returns `None` if there is no child corresponding to token SEMICOLON
    fn SEMICOLON(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_SEMICOLON, 0)
    }
}

impl<'input> AsyncBiChannelDeclContextAttrs<'input> for AsyncBiChannelDeclContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn asyncBiChannelDecl(
        &mut self,
    ) -> Result<Rc<AsyncBiChannelDeclContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx =
            AsyncBiChannelDeclContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog
            .base
            .enter_rule(_localctx.clone(), 16, RULE_asyncBiChannelDecl);
        let mut _localctx: Rc<AsyncBiChannelDeclContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(119);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_ASYNC {
                    {
                        recog.base.set_state(118);
                        recog
                            .base
                            .match_token(Fiducia_ASYNC, &mut recog.err_handler)?;
                    }
                }

                recog.base.set_state(121);
                recog
                    .base
                    .match_token(Fiducia_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(122);
                recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;

                recog.base.set_state(123);
                recog
                    .base
                    .match_token(Fiducia_EQUALS, &mut recog.err_handler)?;

                recog.base.set_state(124);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, AsyncBiChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(125);
                recog
                    .base
                    .match_token(Fiducia_BI_CHAN, &mut recog.err_handler)?;

                recog.base.set_state(126);
                let tmp = recog.base.match_token(Fiducia_ID, &mut recog.err_handler)?;
                cast_mut::<_, AsyncBiChannelDeclContext>(&mut _localctx).pdId = Some(tmp.clone());

                recog.base.set_state(128);
                recog.err_handler.sync(&mut recog.base)?;
                _la = recog.base.input.la(1);
                if _la == Fiducia_SEMICOLON {
                    {
                        recog.base.set_state(127);
                        recog
                            .base
                            .match_token(Fiducia_SEMICOLON, &mut recog.err_handler)?;
                    }
                }
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
//------------------- secLabel ----------------
pub type SecLabelContextAll<'input> = SecLabelContext<'input>;

pub type SecLabelContext<'input> = BaseParserRuleContext<'input, SecLabelContextExt<'input>>;

#[derive(Clone)]
pub struct SecLabelContextExt<'input> {
    ph: PhantomData<&'input str>,
}

impl<'input> FiduciaContext<'input> for SecLabelContext<'input> {}

impl<'input, 'a> Listenable<dyn FiduciaListener<'input> + 'a> for SecLabelContext<'input> {
    fn enter(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.enter_every_rule(self)?;
        listener.enter_secLabel(self);
        Ok(())
    }
    fn exit(&self, listener: &mut (dyn FiduciaListener<'input> + 'a)) -> Result<(), ANTLRError> {
        listener.exit_secLabel(self);
        listener.exit_every_rule(self)?;
        Ok(())
    }
}

impl<'input, 'a> Visitable<dyn FiduciaVisitor<'input> + 'a> for SecLabelContext<'input> {
    fn accept(&self, visitor: &mut (dyn FiduciaVisitor<'input> + 'a)) {
        visitor.visit_secLabel(self);
    }
}

impl<'input> CustomRuleContext<'input> for SecLabelContextExt<'input> {
    type TF = LocalTokenFactory<'input>;
    type Ctx = FiduciaContextType;
    fn get_rule_index(&self) -> usize {
        RULE_secLabel
    }
    //fn type_rule_index() -> usize where Self: Sized { RULE_secLabel }
}
antlr4rust::tid! {SecLabelContextExt<'a>}

impl<'input> SecLabelContextExt<'input> {
    fn new(
        parent: Option<Rc<dyn FiduciaContext<'input> + 'input>>,
        invoking_state: i32,
    ) -> Rc<SecLabelContextAll<'input>> {
        Rc::new(BaseParserRuleContext::new_parser_ctx(
            parent,
            invoking_state,
            SecLabelContextExt { ph: PhantomData },
        ))
    }
}

pub trait SecLabelContextAttrs<'input>:
    FiduciaContext<'input> + BorrowMut<SecLabelContextExt<'input>>
{
    /// Retrieves first TerminalNode corresponding to token HIGH
    /// Returns `None` if there is no child corresponding to token HIGH
    fn HIGH(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_HIGH, 0)
    }
    /// Retrieves first TerminalNode corresponding to token LOW
    /// Returns `None` if there is no child corresponding to token LOW
    fn LOW(&self) -> Option<Rc<TerminalNode<'input, FiduciaContextType>>>
    where
        Self: Sized,
    {
        self.get_token(Fiducia_LOW, 0)
    }
}

impl<'input> SecLabelContextAttrs<'input> for SecLabelContext<'input> {}

impl<'input, I> Fiducia<'input, I>
where
    I: TokenStream<'input, TF = LocalTokenFactory<'input>> + TidAble<'input>,
{
    pub fn secLabel(&mut self) -> Result<Rc<SecLabelContextAll<'input>>, ANTLRError> {
        let mut recog = self;
        let _parentctx = recog.ctx.take();
        let mut _localctx = SecLabelContextExt::new(_parentctx.clone(), recog.base.get_state());
        recog.base.enter_rule(_localctx.clone(), 18, RULE_secLabel);
        let mut _localctx: Rc<SecLabelContextAll> = _localctx;
        let mut _la: i32 = -1;
        let result: Result<(), ANTLRError> = (|| {
            //recog.base.enter_outer_alt(_localctx.clone(), 1)?;
            recog.base.enter_outer_alt(None, 1)?;
            {
                recog.base.set_state(130);
                _la = recog.base.input.la(1);
                if { !(_la == Fiducia_HIGH || _la == Fiducia_LOW) } {
                    recog.err_handler.recover_inline(&mut recog.base)?;
                } else {
                    if recog.base.input.la(1) == TOKEN_EOF {
                        recog.base.matched_eof = true
                    };
                    recog.err_handler.report_match(&mut recog.base);
                    recog.base.consume(&mut recog.err_handler);
                }
            }
            Ok(())
        })();
        match result {
            Ok(_) => {}
            Err(e @ ANTLRError::FallThrough(_)) => return Err(e),
            Err(ref re) => {
                //_localctx.exception = re;
                recog.err_handler.report_error(&mut recog.base, re);
                recog.err_handler.recover(&mut recog.base, re)?;
            }
        }
        recog.base.exit_rule()?;

        Ok(_localctx)
    }
}
lazy_static! {
    static ref _ATN: Arc<ATN> =
        Arc::new(ATNDeserializer::new(None).deserialize(&mut _serializedATN.iter()));
    static ref _decision_to_DFA: Arc<Vec<antlr4rust::RwLock<DFA>>> = {
        let mut dfa = Vec::new();
        let size = _ATN.decision_to_state.len() as i32;
        for i in 0..size {
            dfa.push(DFA::new(_ATN.clone(), _ATN.get_decision_state(i), i).into())
        }
        Arc::new(dfa)
    };
    static ref _serializedATN: Vec<i32> = vec![
        4, 1, 31, 133, 2, 0, 7, 0, 2, 1, 7, 1, 2, 2, 7, 2, 2, 3, 7, 3, 2, 4, 7, 4, 2, 5, 7, 5, 2,
        6, 7, 6, 2, 7, 7, 7, 2, 8, 7, 8, 2, 9, 7, 9, 1, 0, 5, 0, 22, 8, 0, 10, 0, 12, 0, 25, 9, 0,
        1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 3, 1, 33, 8, 1, 1, 2, 3, 2, 36, 8, 2, 1, 2, 1, 2, 1, 2,
        1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 3, 2, 47, 8, 2, 3, 2, 49, 8, 2, 1, 2, 1, 2, 3, 2, 53,
        8, 2, 3, 2, 55, 8, 2, 1, 2, 1, 2, 1, 2, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1,
        3, 3, 3, 69, 8, 3, 3, 3, 71, 8, 3, 1, 3, 1, 3, 3, 3, 75, 8, 3, 1, 3, 1, 3, 1, 3, 1, 4, 1,
        4, 1, 4, 1, 4, 1, 4, 5, 4, 85, 8, 4, 10, 4, 12, 4, 88, 9, 4, 1, 4, 1, 4, 1, 5, 1, 5, 1, 5,
        3, 5, 95, 8, 5, 1, 6, 1, 6, 1, 6, 1, 6, 1, 6, 1, 6, 1, 6, 1, 6, 3, 6, 105, 8, 6, 1, 7, 3,
        7, 108, 8, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 3, 7, 117, 8, 7, 1, 8, 3, 8, 120,
        8, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 3, 8, 129, 8, 8, 1, 9, 1, 9, 1, 9, 0, 0,
        10, 0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 0, 1, 1, 0, 5, 6, 142, 0, 23, 1, 0, 0, 0, 2, 32, 1,
        0, 0, 0, 4, 35, 1, 0, 0, 0, 6, 59, 1, 0, 0, 0, 8, 79, 1, 0, 0, 0, 10, 94, 1, 0, 0, 0, 12,
        96, 1, 0, 0, 0, 14, 107, 1, 0, 0, 0, 16, 119, 1, 0, 0, 0, 18, 130, 1, 0, 0, 0, 20, 22, 3,
        2, 1, 0, 21, 20, 1, 0, 0, 0, 22, 25, 1, 0, 0, 0, 23, 21, 1, 0, 0, 0, 23, 24, 1, 0, 0, 0,
        24, 26, 1, 0, 0, 0, 25, 23, 1, 0, 0, 0, 26, 27, 5, 0, 0, 1, 27, 1, 1, 0, 0, 0, 28, 33, 3,
        4, 2, 0, 29, 33, 3, 6, 3, 0, 30, 33, 3, 10, 5, 0, 31, 33, 3, 8, 4, 0, 32, 28, 1, 0, 0, 0,
        32, 29, 1, 0, 0, 0, 32, 30, 1, 0, 0, 0, 32, 31, 1, 0, 0, 0, 33, 3, 1, 0, 0, 0, 34, 36, 3,
        18, 9, 0, 35, 34, 1, 0, 0, 0, 35, 36, 1, 0, 0, 0, 36, 37, 1, 0, 0, 0, 37, 38, 5, 8, 0, 0,
        38, 39, 5, 25, 0, 0, 39, 40, 5, 20, 0, 0, 40, 41, 5, 7, 0, 0, 41, 42, 5, 8, 0, 0, 42, 43,
        5, 21, 0, 0, 43, 48, 5, 27, 0, 0, 44, 46, 5, 18, 0, 0, 45, 47, 5, 26, 0, 0, 46, 45, 1, 0,
        0, 0, 46, 47, 1, 0, 0, 0, 47, 49, 1, 0, 0, 0, 48, 44, 1, 0, 0, 0, 48, 49, 1, 0, 0, 0, 49,
        54, 1, 0, 0, 0, 50, 52, 5, 18, 0, 0, 51, 53, 5, 26, 0, 0, 52, 51, 1, 0, 0, 0, 52, 53, 1, 0,
        0, 0, 53, 55, 1, 0, 0, 0, 54, 50, 1, 0, 0, 0, 54, 55, 1, 0, 0, 0, 55, 56, 1, 0, 0, 0, 56,
        57, 5, 22, 0, 0, 57, 58, 5, 19, 0, 0, 58, 5, 1, 0, 0, 0, 59, 60, 5, 9, 0, 0, 60, 61, 5, 25,
        0, 0, 61, 62, 5, 20, 0, 0, 62, 63, 5, 7, 0, 0, 63, 64, 5, 9, 0, 0, 64, 65, 5, 21, 0, 0, 65,
        70, 5, 27, 0, 0, 66, 68, 5, 18, 0, 0, 67, 69, 5, 27, 0, 0, 68, 67, 1, 0, 0, 0, 68, 69, 1,
        0, 0, 0, 69, 71, 1, 0, 0, 0, 70, 66, 1, 0, 0, 0, 70, 71, 1, 0, 0, 0, 71, 74, 1, 0, 0, 0,
        72, 73, 5, 18, 0, 0, 73, 75, 5, 27, 0, 0, 74, 72, 1, 0, 0, 0, 74, 75, 1, 0, 0, 0, 75, 76,
        1, 0, 0, 0, 76, 77, 5, 22, 0, 0, 77, 78, 5, 19, 0, 0, 78, 7, 1, 0, 0, 0, 79, 80, 5, 1, 0,
        0, 80, 81, 5, 20, 0, 0, 81, 86, 5, 25, 0, 0, 82, 83, 5, 14, 0, 0, 83, 85, 5, 25, 0, 0, 84,
        82, 1, 0, 0, 0, 85, 88, 1, 0, 0, 0, 86, 84, 1, 0, 0, 0, 86, 87, 1, 0, 0, 0, 87, 89, 1, 0,
        0, 0, 88, 86, 1, 0, 0, 0, 89, 90, 5, 19, 0, 0, 90, 9, 1, 0, 0, 0, 91, 95, 3, 12, 6, 0, 92,
        95, 3, 14, 7, 0, 93, 95, 3, 16, 8, 0, 94, 91, 1, 0, 0, 0, 94, 92, 1, 0, 0, 0, 94, 93, 1, 0,
        0, 0, 95, 11, 1, 0, 0, 0, 96, 97, 5, 3, 0, 0, 97, 98, 5, 2, 0, 0, 98, 99, 5, 25, 0, 0, 99,
        100, 5, 20, 0, 0, 100, 101, 5, 25, 0, 0, 101, 102, 5, 13, 0, 0, 102, 104, 5, 25, 0, 0, 103,
        105, 5, 19, 0, 0, 104, 103, 1, 0, 0, 0, 104, 105, 1, 0, 0, 0, 105, 13, 1, 0, 0, 0, 106,
        108, 5, 4, 0, 0, 107, 106, 1, 0, 0, 0, 107, 108, 1, 0, 0, 0, 108, 109, 1, 0, 0, 0, 109,
        110, 5, 2, 0, 0, 110, 111, 5, 25, 0, 0, 111, 112, 5, 20, 0, 0, 112, 113, 5, 25, 0, 0, 113,
        114, 5, 13, 0, 0, 114, 116, 5, 25, 0, 0, 115, 117, 5, 19, 0, 0, 116, 115, 1, 0, 0, 0, 116,
        117, 1, 0, 0, 0, 117, 15, 1, 0, 0, 0, 118, 120, 5, 4, 0, 0, 119, 118, 1, 0, 0, 0, 119, 120,
        1, 0, 0, 0, 120, 121, 1, 0, 0, 0, 121, 122, 5, 2, 0, 0, 122, 123, 5, 25, 0, 0, 123, 124, 5,
        20, 0, 0, 124, 125, 5, 25, 0, 0, 125, 126, 5, 12, 0, 0, 126, 128, 5, 25, 0, 0, 127, 129, 5,
        19, 0, 0, 128, 127, 1, 0, 0, 0, 128, 129, 1, 0, 0, 0, 129, 17, 1, 0, 0, 0, 130, 131, 7, 0,
        0, 0, 131, 19, 1, 0, 0, 0, 17, 23, 32, 35, 46, 48, 52, 54, 68, 70, 74, 86, 94, 104, 107,
        116, 119, 128
    ];
}
