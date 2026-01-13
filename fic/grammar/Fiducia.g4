grammar Fiducia;

// ========================================
// Parser Rules
// ========================================

program
    : (declaration)* EOF
    ;

declaration
    : memoryRegionDecl
    | protectionDomainDecl
    | channelDecl
    | systemDecl
    ;

// Memory Region Declaration
memoryRegionDecl
    : secLabel? 'MemoryRegion' ID '=' 'new' 'MemoryRegion'
      '(' pageCount=NUMBER (',' pageSize=HEX_NUMBER?)? (',' physAddr=HEX_NUMBER?)? ')' ';'
    ;

// Protection Domain Declaration
protectionDomainDecl
    : 'ProtectionDomain' ID '=' 'new' 'ProtectionDomain'
      '(' priority=NUMBER (',' budget=NUMBER?)? (',' period=NUMBER)? ')' ';'
    ;

// System Declaration
systemDecl
    : 'System' '=' pdId=ID ('|||' pdId=ID)* ';'
    ;

// Channel Declaration
channelDecl
    : syncChannelDecl
    | asyncChannelDecl
    ;

syncChannelDecl
    : 'Sync' 'Chan' ID '=' pdId=ID '-->' pdId=ID ';'?
    ;

asyncChannelDecl
    : 'Async'? 'Chan' ID '=' pdId=ID '<->' pdId=ID ';'?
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
SYSTEM      : 'System' ;
CHAN        : 'Chan' ;
SYNC        : 'Sync' ;
ASYNC       : 'Async';     
HIGH        : 'High' ;
LOW         : 'Low' ;
NEW         : 'new' ;
MEMORY_REGION : 'MemoryRegion' ;
PROTECTION_DOMAIN : 'ProtectionDomain' ;
TRUE        : 'true' ;
FALSE       : 'false' ;

// Operators
BI_CHAN          : '<->' ;
UNI_CHAN         : '-->' ;
INTERLEAVE         : '|||' ;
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
