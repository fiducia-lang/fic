parser grammar Fiducia;

options {
    tokenVocab = Lexer; // Links to Lexer.tokens
}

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
    | asyncUniChannelDecl
    | asyncBiChannelDecl
    ;

syncChannelDecl
    : 'Sync' 'Chan' ID '=' pdId=ID '-->' pdId=ID ';'?
    ;

asyncUniChannelDecl
    : 'Async'? 'Chan' ID '=' pdId=ID '-->' pdId=ID ';'?
    ;

asyncBiChannelDecl
    : 'Async'? 'Chan' ID '=' pdId=ID '<->' pdId=ID ';'?
    ;


// ========================================
// Security Labels
// ========================================

secLabel
    : 'High'
    | 'Low'
    ;