grammar Fiducia;

// ========================================
// Parser Rules
// ========================================

program
    : (declaration | statement)* EOF
    ;

declaration
    : memoryRegionDecl
    | moduleDecl
    | systemDecl
    | channelDecl
    ;

statement
    : protectionDomainDecl
    | mappingDecl
    | mapStatement
    | irqStatement
    | fieldAccessStatement
    ;

// Memory Region Declaration
memoryRegionDecl
    : secLabel? 'MemoryRegion' ID '=' 'new' 'MemoryRegion'
      '(' pageCount=NUMBER (',' pageSize=HEX_NUMBER?)? (',' physAddr=HEX_NUMBER?)? ')' ';'
    ;

// Module Declaration
moduleDecl
    : 'Module' ID '{' statement* '}'
    ;

// Protection Domain Declaration
protectionDomainDecl
    : secLabel? 'ProtectionDomain' ID '=' 'new' 'ProtectionDomain'
      '(' priority=NUMBER ',' programPath=STRING (',' budget=NUMBER?)? (',' period=NUMBER)? ')' ';'
    ;

// Mapping Declaration
mappingDecl
    : secLabel? 'Mapping' ID '=' ID '.' 'map'
      '(' '&' memRegionRef=ID ',' permission=STRING (',' cached=bools)? ')' ';'?
    ;

// Map Statement (without assigning to variable)
mapStatement
    : ID '.' 'map' '(' '&' memRegionRef=ID ',' permission=STRING (',' cached=bools)? ')' ';'
    ;

// IRQ Statement
irqStatement
    : ID '.' 'irq' '(' irqNum=NUMBER ')' ';'
    ;

// Field Access Statement (for mapping.vaddr, mr.phys_addr)
fieldAccessStatement
    : secLabel? 'uint_ptr' ID '=' objRef=ID '.' fieldName=ID ';'
    ;

// System Declaration
systemDecl
    : 'System' '=' moduleRef ('|||' moduleRef)* ';'
    ;

moduleRef
    : ID
    ;

// Channel Declaration
channelDecl
    : syncChannelDecl
    | asyncChannelDecl
    ;

syncChannelDecl
    : 'Sync' 'Chan' ID '=' pdEndpoint '-->' pdEndpoint ';'?
    ;

asyncChannelDecl
    : 'Chan' ID '=' pdEndpoint '<->' pdEndpoint ';'?
    ;

pdEndpoint
    : moduleId=ID '.' pdId=ID
    ;

// ========================================
// Security Labels
// ========================================

secLabel
    : 'High'
    | 'Low'
    ;

bools
    : 'true'
    | 'false'
    ;

// ========================================
// Lexer Rules
// ========================================

// Keywords
MODULE      : 'Module' ;
SYSTEM      : 'System' ;
CHAN        : 'Chan' ;
SYNC_CHAN   : 'Sync' 'Chan' ;
HIGH        : 'High' ;
LOW         : 'Low' ;
NEW         : 'new' ;
MEMORY_REGION : 'MemoryRegion' ;
PROTECTION_DOMAIN : 'ProtectionDomain' ;
MAPPING     : 'Mapping' ;
UINT_PTR    : 'uint_ptr' ;
TRUE        : 'true' ;
FALSE       : 'false' ;

// Operators
ARROW_LEFT_RIGHT : '<->' ;
ARROW_RIGHT      : '-->' ;
PARALLEL         : '|||' ;
AMPERSAND        : '&' ;
ASTERISK         : '*' ;
DOT              : '.' ;
COMMA            : ',' ;
SEMICOLON        : ';' ;
EQUALS           : '=' ;
LPAREN           : '(' ;
RPAREN           : ')' ;
LBRACE           : '{' ;
RBRACE           : '}' ;

// Identifiers
ID
    : [a-zA-Z_][a-zA-Z0-9_]*
    ;

// Numbers
HEX_NUMBER
    : '0x' [0-9a-fA-F_]+
    ;

NUMBER
    : [0-9][0-9_]*
    ;

// Strings (for permissions and file paths)
STRING
    : '"' (~["\r\n])* '"'
    ;

// Comments
LINE_COMMENT
    : '//' ~[\r\n]* -> skip
    ;

BLOCK_COMMENT
    : '/*' .*? '*/' -> skip
    ;

// Whitespace
WS
    : [ \t\r\n]+ -> skip
    ;
