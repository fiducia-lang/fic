//! Parser for Fiducia statements.
//!
//! Currently supports variable declarations (`ident: Type ;`). Assignment
//! and call statements are scaffolded but not yet implemented.

use winnow::combinator::{alt, delimited, seq, terminated};
use winnow::Parser;

use crate::ast::{Assign, CExpr, Statement, VarDecl};
use crate::parser::lexer::{identifier, ws};
use crate::parser::{parse_expr, PResult};

use super::expr::call_expr;
use super::types::parse as parse_type;

/// Parse a single statement.
pub fn parse<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Statement> + 'i {
    move |input: &mut &'i str| {
        delimited(
            ws,
            alt((
                var_decl(full_input).map(Statement::Decl),
                assign(full_input).map(Statement::Assign),
                call(full_input).map(Statement::Call),
            )),
            ws,
        )
        .parse_next(input)
    }
}

/// Parse a variable declaration: `ident ':' Type ';'`.
pub fn var_decl<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<VarDecl> + 'i {
    move |input: &mut &'i str| {
        let start = full_input.len() - input.len();
        let mut decl = seq! {
            VarDecl {
                var_name: terminated(identifier.map(str::to_string), (ws, ':', ws)),
                type_name: parse_type,
                _: (ws, ';'),
                span: "".value(0..0usize),
            }
        }
        .parse_next(input)?;
        let end = full_input.len() - input.len();
        decl.span = start..end;
        Ok(decl)
    }
}

fn assign<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<Assign> + 'i {
    move |input: &mut &'i str| {
        seq! ( Assign {
            var_name: terminated(identifier.map(str::to_string),(ws, '=' , ws)),
            rhs: parse_expr(full_input),
            _: (ws, ';'),
        })
        .parse_next(input)
    }
}

/// Parse a call statement: `alias.fn_name(args) ;`.
fn call<'i>(full_input: &'i str) -> impl FnMut(&mut &'i str) -> PResult<CExpr> + 'i {
    move |input: &mut &'i str| {
        let cexpr = call_expr(full_input).parse_next(input)?;
        (ws, ';').parse_next(input)?;
        Ok(cexpr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Expr, PrimitiveType, Type};

    #[test]
    fn test_var_decl_basic() {
        let input = "x: int;";
        let mut remaining = input;
        let decl = var_decl(input)(&mut remaining).unwrap();
        assert_eq!(decl.type_name, Type::Primitive(PrimitiveType::Int));
        assert_eq!(decl.var_name, "x");
        assert_eq!(decl.span, 0..input.len());
    }

    #[test]
    fn test_var_decl_extra_whitespace() {
        let input = "counter  :  uint32   ;";
        let mut remaining = input;
        let decl = var_decl(input)(&mut remaining).unwrap();
        assert_eq!(decl.type_name, Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(decl.var_name, "counter");
    }

    #[test]
    fn test_var_decl_missing_semicolon() {
        let input = "x: int";
        let mut remaining = input;
        assert!(var_decl(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_statement_parse_returns_call() {
        let input = "eth.send_packet();";
        let mut remaining = input;
        let stmt = parse(input)(&mut remaining).unwrap();
        match stmt {
            Statement::Call(c) => {
                assert_eq!(c.alias, "eth");
                assert_eq!(c.fn_name, "send_packet");
            }
            _ => panic!("expected Statement::Call"),
        }
    }

    #[test]
    fn test_assign_basic() {
        let input = "result = eth.recv_packet();";
        let mut remaining = input;
        let stmt = parse(input)(&mut remaining).unwrap();
        match stmt {
            Statement::Assign(a) => {
                assert_eq!(a.var_name, "result");
                match a.rhs {
                    Expr::Call(c) => {
                        assert_eq!(c.alias, "eth");
                        assert_eq!(c.fn_name, "recv_packet");
                    }
                    _ => panic!("expected Expr::Call on RHS"),
                }
            }
            _ => panic!("expected Statement::Assign"),
        }
    }

    #[test]
    fn test_assign_missing_semicolon() {
        let input = "x = eth.go()";
        let mut remaining = input;
        assert!(assign(input)(&mut remaining).is_err());
    }

    #[test]
    fn test_statement_parse_returns_decl() {
        let input = "ready: bool;";
        let mut remaining = input;
        let stmt = parse(input)(&mut remaining).unwrap();
        match stmt {
            Statement::Decl(d) => {
                assert_eq!(d.var_name, "ready");
                assert_eq!(d.type_name, Type::Primitive(PrimitiveType::Bool));
            }
            _ => panic!("expected Statement::Decl"),
        }
    }
}
