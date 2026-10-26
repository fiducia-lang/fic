//! Parser for Fiducia statements.
//!
//! Currently supports variable declarations (`ident: Type ;`). Assignment
//! and call statements are scaffolded but not yet implemented.

use winnow::combinator::{alt, cut_err, delimited, preceded, separated, seq, terminated};
use winnow::error::{StrContext, StrContextValue};
use winnow::Parser;

use crate::ast::{Assign, CExpr, Dbg, DbgArg, Statement, VarDecl};
use crate::parser::lexer::{binder, identifier, keyword, reserved, text, ws, Input};
use crate::parser::{parse_expr, PResult};

use super::expr::call_expr;
use super::types::parse as parse_type;

/// Parse a single statement.
pub fn parse(input: &mut Input<'_>) -> PResult<Statement> {
    delimited(
        ws,
        alt((
            var_decl.map(Statement::Decl),
            assign.map(Statement::Assign),
            call.map(Statement::Call),
            dbg.map(Statement::Dbg),
        )),
        ws,
    )
    .parse_next(input)
}

/// Parse a variable declaration: `ident ':' Type ';'`.
pub fn var_decl(input: &mut Input<'_>) -> PResult<VarDecl> {
    let (mut decl, span) = seq! {
        VarDecl {
            var_name: terminated(binder.map(str::to_string), (ws, ':', ws)),
            type_name: parse_type,
            _: (ws, ';'),
            span: "".value(0..0usize),
        }
    }
    .with_span()
    .parse_next(input)?;
    decl.span = span;
    Ok(decl)
}

fn assign(input: &mut Input<'_>) -> PResult<Assign> {
    let (mut assign, span) = seq! ( Assign {
        var_name: terminated(identifier.map(str::to_string),(ws, '=' , ws)),
        rhs: parse_expr,
        _: (ws, ';'),
        span: "".value(0..0usize),
    })
    .with_span()
    .parse_next(input)?;
    assign.span = span;
    Ok(assign)
}

/// Parse a call statement: `alias.fn_name(args) ;`.
fn call(input: &mut Input<'_>) -> PResult<CExpr> {
    let cexpr = call_expr.parse_next(input)?;
    (ws, ';').parse_next(input)?;
    Ok(cexpr)
}

/// Parse a debug statement: `dbg '(' (text | expr),* ')' ';'`, committed
/// after `dbg`.
fn dbg(input: &mut Input<'_>) -> PResult<Dbg> {
    let arg = alt((text.map(DbgArg::Text), parse_expr.map(DbgArg::Expr)));
    let (args, span) = preceded(
        reserved(keyword::DBG),
        cut_err(delimited(
            (ws, '(', ws),
            separated(0.., arg, (ws, ',', ws)),
            (ws, ')', ws, ';'),
        ))
        .context(StrContext::Expected(StrContextValue::Description(
            "dbg(arg, ...); with text or integer arguments",
        ))),
    )
    .with_span()
    .parse_next(input)?;
    Ok(Dbg { args, span })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Expr, ExprKind, PrimitiveType, Type};
    use winnow::error::ErrMode;
    use winnow::stream::LocatingSlice;

    #[test]
    fn test_var_decl_basic() {
        let input = "x: int;";
        let mut remaining = LocatingSlice::new(input);
        let decl = var_decl(&mut remaining).unwrap();
        assert_eq!(decl.type_name, Type::Primitive(PrimitiveType::Int));
        assert_eq!(decl.var_name, "x");
        assert_eq!(decl.span, 0..input.len());
    }

    #[test]
    fn test_var_decl_extra_whitespace() {
        let input = "counter  :  uint32   ;";
        let mut remaining = LocatingSlice::new(input);
        let decl = var_decl(&mut remaining).unwrap();
        assert_eq!(decl.type_name, Type::Primitive(PrimitiveType::UInt32));
        assert_eq!(decl.var_name, "counter");
    }

    #[test]
    fn test_var_decl_missing_semicolon() {
        let input = "x: int";
        let mut remaining = LocatingSlice::new(input);
        assert!(var_decl(&mut remaining).is_err());
    }

    #[test]
    fn test_statement_parse_returns_call() {
        let input = "eth.send_packet();";
        let mut remaining = LocatingSlice::new(input);
        let stmt = parse(&mut remaining).unwrap();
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
        let mut remaining = LocatingSlice::new(input);
        let stmt = parse(&mut remaining).unwrap();
        match stmt {
            Statement::Assign(a) => {
                assert_eq!(a.var_name, "result");
                assert_eq!(a.span, 0..input.len(), "the whole statement, `;` included");
                match a.rhs.kind {
                    ExprKind::Call(c) => {
                        assert_eq!(c.alias, "eth");
                        assert_eq!(c.fn_name, "recv_packet");
                    }
                    _ => panic!("expected ExprKind::Call on RHS"),
                }
            }
            _ => panic!("expected Statement::Assign"),
        }
    }

    #[test]
    fn test_assign_missing_semicolon() {
        let input = "x = eth.go()";
        let mut remaining = LocatingSlice::new(input);
        assert!(assign(&mut remaining).is_err());
    }

    #[test]
    fn dbg_takes_text_and_expressions() {
        let input = r#"dbg("round ", r + 1, "\n");"#;
        let mut remaining = LocatingSlice::new(input);
        let Statement::Dbg(d) = parse(&mut remaining).unwrap() else {
            panic!("expected Statement::Dbg");
        };
        assert_eq!(d.span, 0..input.len());
        assert!(matches!(&d.args[..], [
            DbgArg::Text(a),
            DbgArg::Expr(Expr { kind: ExprKind::Binary { .. }, .. }),
            DbgArg::Text(b),
        ] if a == "round " && b == "\n"));
    }

    #[test]
    fn dbg_is_committed() {
        for input in ["dbg(1)", "dbg 1;", r#"dbg("a\q");"#] {
            let mut remaining = LocatingSlice::new(input);
            assert!(
                matches!(parse(&mut remaining), Err(ErrMode::Cut(_))),
                "{input}"
            );
        }
    }

    #[test]
    fn test_statement_parse_returns_decl() {
        let input = "ready: bool;";
        let mut remaining = LocatingSlice::new(input);
        let stmt = parse(&mut remaining).unwrap();
        match stmt {
            Statement::Decl(d) => {
                assert_eq!(d.var_name, "ready");
                assert_eq!(d.type_name, Type::Primitive(PrimitiveType::Bool));
            }
            _ => panic!("expected Statement::Decl"),
        }
    }
}
