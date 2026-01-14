// Generated from Lexer.g4 by ANTLR 4.13.2
#![allow(dead_code)]
#![allow(nonstandard_style)]
#![allow(unused_imports)]
#![allow(unused_variables)]
use antlr4rust::atn::ATN;
use antlr4rust::atn_deserializer::ATNDeserializer;
use antlr4rust::char_stream::CharStream;
use antlr4rust::dfa::DFA;
use antlr4rust::error_listener::ErrorListener;
use antlr4rust::int_stream::IntStream;
use antlr4rust::lexer::{BaseLexer, Lexer as LexerTrait, LexerRecog};
use antlr4rust::lexer_atn_simulator::{ILexerATNSimulator, LexerATNSimulator};
use antlr4rust::parser_rule_context::{cast, BaseParserRuleContext, ParserRuleContext};
use antlr4rust::recognizer::{Actions, Recognizer};
use antlr4rust::rule_context::{BaseRuleContext, EmptyContext, EmptyCustomRuleContext};
use antlr4rust::token::*;
use antlr4rust::token_factory::{CommonTokenFactory, TokenAware, TokenFactory};
use antlr4rust::tree::ParseTree;
use antlr4rust::vocabulary::{Vocabulary, VocabularyImpl};
use antlr4rust::PredictionContextCache;
use antlr4rust::TokenSource;

use antlr4rust::{lazy_static, Tid, TidAble, TidExt};

use std::cell::RefCell;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

pub const SYSTEM: i32 = 1;
pub const CHAN: i32 = 2;
pub const SYNC: i32 = 3;
pub const ASYNC: i32 = 4;
pub const HIGH: i32 = 5;
pub const LOW: i32 = 6;
pub const NEW: i32 = 7;
pub const MEMORY_REGION: i32 = 8;
pub const PROTECTION_DOMAIN: i32 = 9;
pub const TRUE: i32 = 10;
pub const FALSE: i32 = 11;
pub const BI_CHAN: i32 = 12;
pub const UNI_CHAN: i32 = 13;
pub const INTERLEAVE: i32 = 14;
pub const AMPERSAND: i32 = 15;
pub const ASTERISK: i32 = 16;
pub const DOT: i32 = 17;
pub const COMMA: i32 = 18;
pub const SEMICOLON: i32 = 19;
pub const EQUALS: i32 = 20;
pub const LPAREN: i32 = 21;
pub const RPAREN: i32 = 22;
pub const LBRACE: i32 = 23;
pub const RBRACE: i32 = 24;
pub const ID: i32 = 25;
pub const HEX_NUMBER: i32 = 26;
pub const NUMBER: i32 = 27;
pub const STRING: i32 = 28;
pub const LINE_COMMENT: i32 = 29;
pub const BLOCK_COMMENT: i32 = 30;
pub const WS: i32 = 31;
pub const channelNames: [&'static str; 0 + 2] = ["DEFAULT_TOKEN_CHANNEL", "HIDDEN"];

pub const modeNames: [&'static str; 1] = ["DEFAULT_MODE"];

pub const ruleNames: [&'static str; 31] = [
    "SYSTEM",
    "CHAN",
    "SYNC",
    "ASYNC",
    "HIGH",
    "LOW",
    "NEW",
    "MEMORY_REGION",
    "PROTECTION_DOMAIN",
    "TRUE",
    "FALSE",
    "BI_CHAN",
    "UNI_CHAN",
    "INTERLEAVE",
    "AMPERSAND",
    "ASTERISK",
    "DOT",
    "COMMA",
    "SEMICOLON",
    "EQUALS",
    "LPAREN",
    "RPAREN",
    "LBRACE",
    "RBRACE",
    "ID",
    "HEX_NUMBER",
    "NUMBER",
    "STRING",
    "LINE_COMMENT",
    "BLOCK_COMMENT",
    "WS",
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

pub type LexerContext<'input> =
    BaseRuleContext<'input, EmptyCustomRuleContext<'input, LocalTokenFactory<'input>>>;
pub type LocalTokenFactory<'input> = CommonTokenFactory;

type From<'a> = <LocalTokenFactory<'a> as TokenFactory<'a>>::From;

pub struct Lexer<'input, Input: CharStream<From<'input>>> {
    base: BaseLexer<'input, LexerActions, Input, LocalTokenFactory<'input>>,
}

antlr4rust::tid! { impl<'input,Input> TidAble<'input> for Lexer<'input,Input> where Input:CharStream<From<'input> > }

impl<'input, Input: CharStream<From<'input>>> Deref for Lexer<'input, Input> {
    type Target = BaseLexer<'input, LexerActions, Input, LocalTokenFactory<'input>>;

    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

impl<'input, Input: CharStream<From<'input>>> DerefMut for Lexer<'input, Input> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.base
    }
}

impl<'input, Input: CharStream<From<'input>>> Lexer<'input, Input> {
    fn get_rule_names(&self) -> &'static [&'static str] {
        &ruleNames
    }
    fn get_literal_names(&self) -> &[Option<&str>] {
        &_LITERAL_NAMES
    }

    fn get_symbolic_names(&self) -> &[Option<&str>] {
        &_SYMBOLIC_NAMES
    }

    fn get_grammar_file_name(&self) -> &'static str {
        "Lexer.g4"
    }

    pub fn new_with_token_factory(input: Input, tf: &'input LocalTokenFactory<'input>) -> Self {
        antlr4rust::recognizer::check_version("0", "5");
        Self {
            base: BaseLexer::new_base_lexer(
                input,
                LexerATNSimulator::new_lexer_atnsimulator(
                    _ATN.clone(),
                    _decision_to_DFA.clone(),
                    _shared_context_cache.clone(),
                ),
                LexerActions {},
                tf,
            ),
        }
    }
}

impl<'input, Input: CharStream<From<'input>>> Lexer<'input, Input>
where
    &'input LocalTokenFactory<'input>: Default,
{
    pub fn new(input: Input) -> Self {
        Lexer::new_with_token_factory(input, <&LocalTokenFactory<'input> as Default>::default())
    }
}

pub struct LexerActions {}

impl LexerActions {}

impl<'input, Input: CharStream<From<'input>>>
    Actions<'input, BaseLexer<'input, LexerActions, Input, LocalTokenFactory<'input>>>
    for LexerActions
{
}

impl<'input, Input: CharStream<From<'input>>> Lexer<'input, Input> {}

impl<'input, Input: CharStream<From<'input>>>
    LexerRecog<'input, BaseLexer<'input, LexerActions, Input, LocalTokenFactory<'input>>>
    for LexerActions
{
}
impl<'input> TokenAware<'input> for LexerActions {
    type TF = LocalTokenFactory<'input>;
}

impl<'input, Input: CharStream<From<'input>>> TokenSource<'input> for Lexer<'input, Input> {
    type TF = LocalTokenFactory<'input>;

    fn next_token(&mut self) -> <Self::TF as TokenFactory<'input>>::Tok {
        self.base.next_token()
    }

    fn get_line(&self) -> isize {
        self.base.get_line()
    }

    fn get_char_position_in_line(&self) -> isize {
        self.base.get_char_position_in_line()
    }

    fn get_input_stream(&mut self) -> Option<&mut dyn IntStream> {
        self.base.get_input_stream()
    }

    fn get_source_name(&self) -> String {
        self.base.get_source_name()
    }

    fn get_token_factory(&self) -> &'input Self::TF {
        self.base.get_token_factory()
    }

    fn get_dfa_string(&self) -> String {
        self.base.get_dfa_string()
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
        4, 0, 31, 235, 6, -1, 2, 0, 7, 0, 2, 1, 7, 1, 2, 2, 7, 2, 2, 3, 7, 3, 2, 4, 7, 4, 2, 5, 7,
        5, 2, 6, 7, 6, 2, 7, 7, 7, 2, 8, 7, 8, 2, 9, 7, 9, 2, 10, 7, 10, 2, 11, 7, 11, 2, 12, 7,
        12, 2, 13, 7, 13, 2, 14, 7, 14, 2, 15, 7, 15, 2, 16, 7, 16, 2, 17, 7, 17, 2, 18, 7, 18, 2,
        19, 7, 19, 2, 20, 7, 20, 2, 21, 7, 21, 2, 22, 7, 22, 2, 23, 7, 23, 2, 24, 7, 24, 2, 25, 7,
        25, 2, 26, 7, 26, 2, 27, 7, 27, 2, 28, 7, 28, 2, 29, 7, 29, 2, 30, 7, 30, 1, 0, 1, 0, 1, 0,
        1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 3,
        1, 3, 1, 3, 1, 3, 1, 3, 1, 3, 1, 4, 1, 4, 1, 4, 1, 4, 1, 4, 1, 5, 1, 5, 1, 5, 1, 5, 1, 6,
        1, 6, 1, 6, 1, 6, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7, 1, 7,
        1, 7, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8, 1, 8,
        1, 8, 1, 8, 1, 8, 1, 9, 1, 9, 1, 9, 1, 9, 1, 9, 1, 10, 1, 10, 1, 10, 1, 10, 1, 10, 1, 10,
        1, 11, 1, 11, 1, 11, 1, 11, 1, 12, 1, 12, 1, 12, 1, 12, 1, 13, 1, 13, 1, 13, 1, 13, 1, 14,
        1, 14, 1, 15, 1, 15, 1, 16, 1, 16, 1, 17, 1, 17, 1, 18, 1, 18, 1, 19, 1, 19, 1, 20, 1, 20,
        1, 21, 1, 21, 1, 22, 1, 22, 1, 23, 1, 23, 1, 24, 1, 24, 5, 24, 175, 8, 24, 10, 24, 12, 24,
        178, 9, 24, 1, 25, 1, 25, 1, 25, 1, 25, 4, 25, 184, 8, 25, 11, 25, 12, 25, 185, 1, 26, 1,
        26, 5, 26, 190, 8, 26, 10, 26, 12, 26, 193, 9, 26, 1, 27, 1, 27, 5, 27, 197, 8, 27, 10, 27,
        12, 27, 200, 9, 27, 1, 27, 1, 27, 1, 28, 1, 28, 1, 28, 1, 28, 5, 28, 208, 8, 28, 10, 28,
        12, 28, 211, 9, 28, 1, 28, 1, 28, 1, 29, 1, 29, 1, 29, 1, 29, 5, 29, 219, 8, 29, 10, 29,
        12, 29, 222, 9, 29, 1, 29, 1, 29, 1, 29, 1, 29, 1, 29, 1, 30, 4, 30, 230, 8, 30, 11, 30,
        12, 30, 231, 1, 30, 1, 30, 1, 220, 0, 31, 1, 1, 3, 2, 5, 3, 7, 4, 9, 5, 11, 6, 13, 7, 15,
        8, 17, 9, 19, 10, 21, 11, 23, 12, 25, 13, 27, 14, 29, 15, 31, 16, 33, 17, 35, 18, 37, 19,
        39, 20, 41, 21, 43, 22, 45, 23, 47, 24, 49, 25, 51, 26, 53, 27, 55, 28, 57, 29, 59, 30, 61,
        31, 1, 0, 8, 3, 0, 65, 90, 95, 95, 97, 122, 4, 0, 48, 57, 65, 90, 95, 95, 97, 122, 4, 0,
        48, 57, 65, 70, 95, 95, 97, 102, 1, 0, 48, 57, 2, 0, 48, 57, 95, 95, 3, 0, 10, 10, 13, 13,
        34, 34, 2, 0, 10, 10, 13, 13, 3, 0, 9, 10, 13, 13, 32, 32, 241, 0, 1, 1, 0, 0, 0, 0, 3, 1,
        0, 0, 0, 0, 5, 1, 0, 0, 0, 0, 7, 1, 0, 0, 0, 0, 9, 1, 0, 0, 0, 0, 11, 1, 0, 0, 0, 0, 13, 1,
        0, 0, 0, 0, 15, 1, 0, 0, 0, 0, 17, 1, 0, 0, 0, 0, 19, 1, 0, 0, 0, 0, 21, 1, 0, 0, 0, 0, 23,
        1, 0, 0, 0, 0, 25, 1, 0, 0, 0, 0, 27, 1, 0, 0, 0, 0, 29, 1, 0, 0, 0, 0, 31, 1, 0, 0, 0, 0,
        33, 1, 0, 0, 0, 0, 35, 1, 0, 0, 0, 0, 37, 1, 0, 0, 0, 0, 39, 1, 0, 0, 0, 0, 41, 1, 0, 0, 0,
        0, 43, 1, 0, 0, 0, 0, 45, 1, 0, 0, 0, 0, 47, 1, 0, 0, 0, 0, 49, 1, 0, 0, 0, 0, 51, 1, 0, 0,
        0, 0, 53, 1, 0, 0, 0, 0, 55, 1, 0, 0, 0, 0, 57, 1, 0, 0, 0, 0, 59, 1, 0, 0, 0, 0, 61, 1, 0,
        0, 0, 1, 63, 1, 0, 0, 0, 3, 70, 1, 0, 0, 0, 5, 75, 1, 0, 0, 0, 7, 80, 1, 0, 0, 0, 9, 86, 1,
        0, 0, 0, 11, 91, 1, 0, 0, 0, 13, 95, 1, 0, 0, 0, 15, 99, 1, 0, 0, 0, 17, 112, 1, 0, 0, 0,
        19, 129, 1, 0, 0, 0, 21, 134, 1, 0, 0, 0, 23, 140, 1, 0, 0, 0, 25, 144, 1, 0, 0, 0, 27,
        148, 1, 0, 0, 0, 29, 152, 1, 0, 0, 0, 31, 154, 1, 0, 0, 0, 33, 156, 1, 0, 0, 0, 35, 158, 1,
        0, 0, 0, 37, 160, 1, 0, 0, 0, 39, 162, 1, 0, 0, 0, 41, 164, 1, 0, 0, 0, 43, 166, 1, 0, 0,
        0, 45, 168, 1, 0, 0, 0, 47, 170, 1, 0, 0, 0, 49, 172, 1, 0, 0, 0, 51, 179, 1, 0, 0, 0, 53,
        187, 1, 0, 0, 0, 55, 194, 1, 0, 0, 0, 57, 203, 1, 0, 0, 0, 59, 214, 1, 0, 0, 0, 61, 229, 1,
        0, 0, 0, 63, 64, 5, 83, 0, 0, 64, 65, 5, 121, 0, 0, 65, 66, 5, 115, 0, 0, 66, 67, 5, 116,
        0, 0, 67, 68, 5, 101, 0, 0, 68, 69, 5, 109, 0, 0, 69, 2, 1, 0, 0, 0, 70, 71, 5, 67, 0, 0,
        71, 72, 5, 104, 0, 0, 72, 73, 5, 97, 0, 0, 73, 74, 5, 110, 0, 0, 74, 4, 1, 0, 0, 0, 75, 76,
        5, 83, 0, 0, 76, 77, 5, 121, 0, 0, 77, 78, 5, 110, 0, 0, 78, 79, 5, 99, 0, 0, 79, 6, 1, 0,
        0, 0, 80, 81, 5, 65, 0, 0, 81, 82, 5, 115, 0, 0, 82, 83, 5, 121, 0, 0, 83, 84, 5, 110, 0,
        0, 84, 85, 5, 99, 0, 0, 85, 8, 1, 0, 0, 0, 86, 87, 5, 72, 0, 0, 87, 88, 5, 105, 0, 0, 88,
        89, 5, 103, 0, 0, 89, 90, 5, 104, 0, 0, 90, 10, 1, 0, 0, 0, 91, 92, 5, 76, 0, 0, 92, 93, 5,
        111, 0, 0, 93, 94, 5, 119, 0, 0, 94, 12, 1, 0, 0, 0, 95, 96, 5, 110, 0, 0, 96, 97, 5, 101,
        0, 0, 97, 98, 5, 119, 0, 0, 98, 14, 1, 0, 0, 0, 99, 100, 5, 77, 0, 0, 100, 101, 5, 101, 0,
        0, 101, 102, 5, 109, 0, 0, 102, 103, 5, 111, 0, 0, 103, 104, 5, 114, 0, 0, 104, 105, 5,
        121, 0, 0, 105, 106, 5, 82, 0, 0, 106, 107, 5, 101, 0, 0, 107, 108, 5, 103, 0, 0, 108, 109,
        5, 105, 0, 0, 109, 110, 5, 111, 0, 0, 110, 111, 5, 110, 0, 0, 111, 16, 1, 0, 0, 0, 112,
        113, 5, 80, 0, 0, 113, 114, 5, 114, 0, 0, 114, 115, 5, 111, 0, 0, 115, 116, 5, 116, 0, 0,
        116, 117, 5, 101, 0, 0, 117, 118, 5, 99, 0, 0, 118, 119, 5, 116, 0, 0, 119, 120, 5, 105, 0,
        0, 120, 121, 5, 111, 0, 0, 121, 122, 5, 110, 0, 0, 122, 123, 5, 68, 0, 0, 123, 124, 5, 111,
        0, 0, 124, 125, 5, 109, 0, 0, 125, 126, 5, 97, 0, 0, 126, 127, 5, 105, 0, 0, 127, 128, 5,
        110, 0, 0, 128, 18, 1, 0, 0, 0, 129, 130, 5, 116, 0, 0, 130, 131, 5, 114, 0, 0, 131, 132,
        5, 117, 0, 0, 132, 133, 5, 101, 0, 0, 133, 20, 1, 0, 0, 0, 134, 135, 5, 102, 0, 0, 135,
        136, 5, 97, 0, 0, 136, 137, 5, 108, 0, 0, 137, 138, 5, 115, 0, 0, 138, 139, 5, 101, 0, 0,
        139, 22, 1, 0, 0, 0, 140, 141, 5, 60, 0, 0, 141, 142, 5, 45, 0, 0, 142, 143, 5, 62, 0, 0,
        143, 24, 1, 0, 0, 0, 144, 145, 5, 45, 0, 0, 145, 146, 5, 45, 0, 0, 146, 147, 5, 62, 0, 0,
        147, 26, 1, 0, 0, 0, 148, 149, 5, 124, 0, 0, 149, 150, 5, 124, 0, 0, 150, 151, 5, 124, 0,
        0, 151, 28, 1, 0, 0, 0, 152, 153, 5, 38, 0, 0, 153, 30, 1, 0, 0, 0, 154, 155, 5, 42, 0, 0,
        155, 32, 1, 0, 0, 0, 156, 157, 5, 46, 0, 0, 157, 34, 1, 0, 0, 0, 158, 159, 5, 44, 0, 0,
        159, 36, 1, 0, 0, 0, 160, 161, 5, 59, 0, 0, 161, 38, 1, 0, 0, 0, 162, 163, 5, 61, 0, 0,
        163, 40, 1, 0, 0, 0, 164, 165, 5, 40, 0, 0, 165, 42, 1, 0, 0, 0, 166, 167, 5, 41, 0, 0,
        167, 44, 1, 0, 0, 0, 168, 169, 5, 123, 0, 0, 169, 46, 1, 0, 0, 0, 170, 171, 5, 125, 0, 0,
        171, 48, 1, 0, 0, 0, 172, 176, 7, 0, 0, 0, 173, 175, 7, 1, 0, 0, 174, 173, 1, 0, 0, 0, 175,
        178, 1, 0, 0, 0, 176, 174, 1, 0, 0, 0, 176, 177, 1, 0, 0, 0, 177, 50, 1, 0, 0, 0, 178, 176,
        1, 0, 0, 0, 179, 180, 5, 48, 0, 0, 180, 181, 5, 120, 0, 0, 181, 183, 1, 0, 0, 0, 182, 184,
        7, 2, 0, 0, 183, 182, 1, 0, 0, 0, 184, 185, 1, 0, 0, 0, 185, 183, 1, 0, 0, 0, 185, 186, 1,
        0, 0, 0, 186, 52, 1, 0, 0, 0, 187, 191, 7, 3, 0, 0, 188, 190, 7, 4, 0, 0, 189, 188, 1, 0,
        0, 0, 190, 193, 1, 0, 0, 0, 191, 189, 1, 0, 0, 0, 191, 192, 1, 0, 0, 0, 192, 54, 1, 0, 0,
        0, 193, 191, 1, 0, 0, 0, 194, 198, 5, 34, 0, 0, 195, 197, 8, 5, 0, 0, 196, 195, 1, 0, 0, 0,
        197, 200, 1, 0, 0, 0, 198, 196, 1, 0, 0, 0, 198, 199, 1, 0, 0, 0, 199, 201, 1, 0, 0, 0,
        200, 198, 1, 0, 0, 0, 201, 202, 5, 34, 0, 0, 202, 56, 1, 0, 0, 0, 203, 204, 5, 47, 0, 0,
        204, 205, 5, 47, 0, 0, 205, 209, 1, 0, 0, 0, 206, 208, 8, 6, 0, 0, 207, 206, 1, 0, 0, 0,
        208, 211, 1, 0, 0, 0, 209, 207, 1, 0, 0, 0, 209, 210, 1, 0, 0, 0, 210, 212, 1, 0, 0, 0,
        211, 209, 1, 0, 0, 0, 212, 213, 6, 28, 0, 0, 213, 58, 1, 0, 0, 0, 214, 215, 5, 47, 0, 0,
        215, 216, 5, 42, 0, 0, 216, 220, 1, 0, 0, 0, 217, 219, 9, 0, 0, 0, 218, 217, 1, 0, 0, 0,
        219, 222, 1, 0, 0, 0, 220, 221, 1, 0, 0, 0, 220, 218, 1, 0, 0, 0, 221, 223, 1, 0, 0, 0,
        222, 220, 1, 0, 0, 0, 223, 224, 5, 42, 0, 0, 224, 225, 5, 47, 0, 0, 225, 226, 1, 0, 0, 0,
        226, 227, 6, 29, 0, 0, 227, 60, 1, 0, 0, 0, 228, 230, 7, 7, 0, 0, 229, 228, 1, 0, 0, 0,
        230, 231, 1, 0, 0, 0, 231, 229, 1, 0, 0, 0, 231, 232, 1, 0, 0, 0, 232, 233, 1, 0, 0, 0,
        233, 234, 6, 30, 0, 0, 234, 62, 1, 0, 0, 0, 8, 0, 176, 185, 191, 198, 209, 220, 231, 1, 6,
        0, 0
    ];
}
