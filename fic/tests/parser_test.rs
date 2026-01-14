use antlr4rust::common_token_stream::CommonTokenStream;
use antlr4rust::input_stream::InputStream;
use fic::parser::{FiduciaLexer, FiduciaParser};

#[test]
fn test_parse_simple_memory_region() {
    let input = "MemoryRegion test = new MemoryRegion(10, 0x1000);";

    let input_stream = InputStream::new(input);
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let result = parser.program();
    assert!(
        result.is_ok(),
        "Parser should successfully parse memory region declaration"
    );
}

#[test]
fn test_parse_protection_domain() {
    let input = "ProtectionDomain pd1 = new ProtectionDomain(100);";

    let input_stream = InputStream::new(input);
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let result = parser.program();
    assert!(
        result.is_ok(),
        "Parser should successfully parse protection domain declaration"
    );
}

#[test]
fn test_parse_channel() {
    let input = "Chan ch1 = pd1 <-> pd2;";

    let input_stream = InputStream::new(input);
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let result = parser.program();
    assert!(
        result.is_ok(),
        "Parser should successfully parse channel declaration"
    );
}

#[test]
fn test_parse_system() {
    let input = "System = pd1 ||| pd2 ||| pd3;";

    let input_stream = InputStream::new(input);
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let result = parser.program();
    assert!(
        result.is_ok(),
        "Parser should successfully parse system declaration"
    );
}

#[test]
fn test_parse_complete_program() {
    let input = r#"
Low MemoryRegion mr1 = new MemoryRegion(1, 0x200000);
High MemoryRegion mr2 = new MemoryRegion(10);

ProtectionDomain pd1 = new ProtectionDomain(100);
ProtectionDomain pd2 = new ProtectionDomain(200, 1000, 100000);

Chan ch1 = pd1 <-> pd2;

System = pd1 ||| pd2;
"#;

    let input_stream = InputStream::new(input);
    let lexer = FiduciaLexer::new(input_stream);
    let token_stream = CommonTokenStream::new(lexer);
    let mut parser = FiduciaParser::new(token_stream);

    let result = parser.program();
    assert!(
        result.is_ok(),
        "Parser should successfully parse complete program"
    );
}
