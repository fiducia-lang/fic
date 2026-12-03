use std::{cell::RefCell, ops::Range, rc::Rc};

use serde::Serialize;

use crate::{
    tyast,
    typ::{rtyp::Typ, scope::Scope},
};

/// A literal value — the base case of the expression grammar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Lit {
    /// Decimal integer literal, e.g. `42`.
    Int(i64),
    /// Hex integer literal, e.g. `0xFF` or `0x3_000_000`.
    Hex(u64),
    /// Boolean literal: `true` or `false`.
    Bool(bool),
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum UnaryOp {
    /// Arithmetic negation: `-e`
    Neg,
    /// Logical not: `!e`
    Not,
    /// Bitwise complement: `~e`
    BitNot,
}

impl UnaryOp {
    /// The operator's spelling.
    pub fn symbol(self) -> &'static str {
        match self {
            UnaryOp::Neg => "-",
            UnaryOp::Not => "!",
            UnaryOp::BitNot => "~",
        }
    }
}

/// Binary operators, grouped by category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BinaryOp {
    // Arithmetic
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Mod,

    // Comparison
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,

    // Logical
    /// `&&`
    And,
    /// `||`
    Or,

    // Bitwise
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
}

impl BinaryOp {
    #[must_use]
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
        )
    }

    #[must_use]
    pub fn is_logical(self) -> bool {
        matches!(self, BinaryOp::And | BinaryOp::Or)
    }

    pub fn symbol(self) -> &'static str {
        match self {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Mod => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitOr => "|",
            BinaryOp::BitXor => "^",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
        }
    }

    pub fn prec(self) -> u8 {
        match self {
            BinaryOp::Or => 1,
            BinaryOp::And => 2,
            BinaryOp::BitOr => 3,
            BinaryOp::BitXor => 4,
            BinaryOp::BitAnd => 5,
            BinaryOp::Eq | BinaryOp::Ne => 6,
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => 7,
            BinaryOp::Shl | BinaryOp::Shr => 8,
            BinaryOp::Add | BinaryOp::Sub => 9,
            BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => 10,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Rc<RefCell<Typ>>,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Lit(Lit),
    Var(String),
    Call(CExpr),
    Sizeof(Rc<RefCell<Typ>>),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Field {
        expr: Box<Expr>,
        field: String,
    },
    Cast {
        expr: Box<Expr>,
        ty: Rc<RefCell<Typ>>,
    },
}

#[derive(Debug, Clone)]
pub struct CExpr {
    pub alias: String,
    pub fn_name: String,
    pub args: Vec<Expr>,
}

pub fn build_expr(expr: &tyast::Expr, scope: Rc<RefCell<Scope>>) -> Expr {
    let expr_kind = match &expr.kind {
        tyast::ExprKind::Lit(l) => ExprKind::Lit(match l {
            tyast::Lit::Hex(u) => Lit::Hex(*u),
            tyast::Lit::Bool(b) => Lit::Bool(*b),
            tyast::Lit::Int(i) => Lit::Int(*i),
        }),
        tyast::ExprKind::Var(v) => ExprKind::Var(v.clone()),
        tyast::ExprKind::Call(c) => ExprKind::Call(CExpr {
            alias: c.alias.clone(),
            fn_name: c.fn_name.clone(),
            args: c
                .args
                .iter()
                .map(|e| build_expr(e, scope.clone()))
                .collect(),
        }),
        tyast::ExprKind::Sizeof(t) => {
            ExprKind::Sizeof(scope.borrow_mut().get_type(t.clone()).unwrap())
        }
        tyast::ExprKind::Unary { op, operand } => ExprKind::Unary {
            op: match op {
                tyast::UnaryOp::Not => UnaryOp::Not,
                tyast::UnaryOp::BitNot => UnaryOp::BitNot,
                tyast::UnaryOp::Neg => UnaryOp::Neg,
            },
            operand: Box::new(build_expr(operand.as_ref(), scope.clone())),
        },
        tyast::ExprKind::Field { expr, field } => ExprKind::Field {
            expr: Box::new(build_expr(expr.as_ref(), scope.clone())),
            field: field.clone(),
        },
        tyast::ExprKind::Cast { expr, ty } => ExprKind::Cast {
            expr: Box::new(build_expr(expr.as_ref(), scope.clone())),
            ty: scope.borrow_mut().get_type(ty.clone()).unwrap(),
        },
        tyast::ExprKind::Binary { op, lhs, rhs } => todo!(),
    };
    Expr {
        kind: expr_kind,
        ty: scope.borrow_mut().get_type(expr.ty.clone()).unwrap(),
    }
}
