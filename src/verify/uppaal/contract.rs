//! The contract side of the lowering: a PD's own code — event bodies,
//! guards, updates — and the contracts of the Pancake functions it calls,
//! as XTA declarations. The one place a foreign call becomes XTA.

use crate::ast::{BinaryOp, CExpr, EvtDecl, Expr as AstExpr, ExprKind, Lit, Statement, UnaryOp};
use crate::foreign::contract::{
    BinOp as TermBinOp, ContractTable, FnContract, Term, UnaryOp as TermUnOp,
};

use super::lower::var_decl;
use super::xta::{
    AssignOp, BinOp, BlockLocalDecl, Expr, FnDecl, Param, Stmt, Type, TypeExpr, UnOp,
};

/// One template-local UPPAAL function for a Pancake export: each `requires`
/// clause an `assert` (one each, so a violation's `file:line` names the
/// clause), then the deterministic `ensures` as the `return`; `void` when
/// there is none and the function is called only for its `assert`s. A
/// `Term::Param` prints as its own name, which is the function's formal
/// parameter — no call-site substitution.
pub(super) fn pancake_function(alias: &str, contract: &FnContract) -> FnDecl {
    let params = contract
        .params
        .iter()
        .map(|p| Param::value(TypeExpr::plain(Type::Int), p))
        .collect();
    let mut body: Vec<Stmt> = contract
        .requires
        .iter()
        .map(|clause| Stmt::Assert(term(clause)))
        .collect();
    let ret = match &contract.retval {
        Some(e) => {
            body.push(Stmt::Return(Some(term(e))));
            Type::Int
        }
        None => Type::Void,
    };
    FnDecl {
        ret: TypeExpr::plain(ret),
        name: format!("{alias}_{}", contract.name),
        params,
        locals: Vec::new(),
        body,
    }
}

/// A contract term as an XTA expression — the one place a contract becomes
/// UPPAAL syntax.
fn term(t: &Term) -> Expr {
    match t {
        Term::Int(n) => Expr::Int(*n),
        Term::Bool(b) => Expr::Bool(*b),
        Term::Param(name) => Expr::ident(name),
        Term::RetVal => Expr::ident("retval"),
        Term::Old(inner) => term(inner),
        Term::Unary { op, operand } => Expr::unary((*op).into(), term(operand)),
        Term::Binary { op, lhs, rhs } => Expr::binary((*op).into(), term(lhs), term(rhs)),
        Term::Ternary { cond, then, els } => Expr::Ternary {
            cond: Box::new(term(cond)),
            then: Box::new(term(then)),
            els: Box::new(term(els)),
        },
    }
}

impl From<TermUnOp> for UnOp {
    fn from(op: TermUnOp) -> Self {
        match op {
            TermUnOp::Not => UnOp::Not,
            TermUnOp::Neg => UnOp::Neg,
        }
    }
}

impl From<TermBinOp> for BinOp {
    fn from(op: TermBinOp) -> Self {
        match op {
            TermBinOp::Add => BinOp::Add,
            TermBinOp::Sub => BinOp::Sub,
            TermBinOp::Mul => BinOp::Mul,
            TermBinOp::Div => BinOp::Div,
            TermBinOp::Mod => BinOp::Mod,
            TermBinOp::Eq => BinOp::Eq,
            TermBinOp::Ne => BinOp::Ne,
            TermBinOp::Lt => BinOp::Lt,
            TermBinOp::Le => BinOp::Le,
            TermBinOp::Gt => BinOp::Gt,
            TermBinOp::Ge => BinOp::Ge,
            TermBinOp::And => BinOp::And,
            TermBinOp::Or => BinOp::Or,
        }
    }
}

/// Expression context. UPPAAL wants booleans in guards and as operands of
/// `&&`/`||`/`!`, and integers elsewhere; a Pancake call in boolean
/// position becomes `(call) != 0` (see [`Contracts::call`]) since the
/// declared function always returns the Pancake word ABI's `int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cx {
    Bool,
    Int,
}

/// Renders expressions and event bodies for one PD, calling the declared
/// function (see [`pancake_function`]) for every call into a Pancake import.
pub(super) struct Contracts<'a> {
    pub(super) pd: &'a str,
    pub(super) contracts: &'a ContractTable,
}

impl Contracts<'_> {
    /// One `evt` declaration as a template-local UPPAAL function.
    pub(super) fn event_function(&self, ev: &EvtDecl) -> FnDecl {
        FnDecl {
            ret: TypeExpr::plain(Type::Void),
            name: ev.name.clone(),
            params: Vec::new(),
            locals: Vec::new(),
            body: ev.body.iter().flat_map(|s| self.stmt(s)).collect(),
        }
    }

    /// One Fiducia statement as UPPAAL statements: a contracted call stays
    /// a call, for its `assert`s; an opaque one is a comment.
    fn stmt(&self, s: &Statement) -> Vec<Stmt> {
        match s {
            Statement::Decl(d) => vec![Stmt::Decl(BlockLocalDecl::Var(var_decl(d, false)))],
            Statement::Assign(a) => vec![Stmt::Expr(Expr::assign(
                Expr::ident(&a.var_name),
                AssignOp::Assign,
                self.expr(&a.rhs, Cx::Int),
            ))],
            Statement::Call(c) => match self.contracts.contract(self.pd, &c.alias, &c.fn_name) {
                Some(_) => vec![Stmt::Expr(self.declared_call(c))],
                None => vec![Stmt::Comment(format!("{}.{}();", c.alias, c.fn_name))],
            },
        }
    }

    /// A transition guard: boolean context. Guards are transition *labels*,
    /// so they leave this module as text.
    pub(super) fn guard(&self, e: &AstExpr) -> String {
        self.expr(e, Cx::Bool).to_string()
    }

    fn expr(&self, e: &AstExpr, cx: Cx) -> Expr {
        match &e.kind {
            ExprKind::Lit(Lit::Bool(b)) => Expr::Bool(*b),
            ExprKind::Lit(Lit::Int(n)) => Expr::Int(i128::from(*n)),
            // UPPAAL reads decimal only.
            ExprKind::Lit(Lit::Hex(n)) => Expr::Int(i128::from(*n)),
            ExprKind::Var(name) => Expr::ident(name),
            ExprKind::Call(c) => self.call(c, cx),
            ExprKind::Sizeof(_) => Expr::Verbatim("/* sizeof */ 0".to_string()),
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::Neg => Expr::unary(UnOp::Neg, self.expr(operand, Cx::Int)),
                UnaryOp::Not => Expr::unary(UnOp::Not, self.expr(operand, Cx::Bool)),
                // UPPAAL has no `~`: the complement as `-x - 1`.
                UnaryOp::BitNot => Expr::binary(
                    BinOp::Sub,
                    Expr::unary(UnOp::Neg, self.expr(operand, Cx::Int)),
                    Expr::Int(1),
                ),
            },
            ExprKind::Field { expr, field } => Expr::Field {
                base: Box::new(self.expr(expr, Cx::Int)),
                name: field.clone(),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let cx = operand_cx(*op);
                Expr::binary((*op).into(), self.expr(lhs, cx), self.expr(rhs, cx))
            }
        }
    }

    /// A call in expression position: a call into a contracted import
    /// (Pancake or C) becomes a call to its declared function with the
    /// rendered arguments; an uncontracted one stays opaque (`0`). For
    /// Pancake, `crate::foreign::pnk` guarantees a retval for every
    /// value-position call, so the second fallback is unreachable there.
    fn call(&self, c: &CExpr, cx: Cx) -> Expr {
        let Some(contract) = self.contracts.contract(self.pd, &c.alias, &c.fn_name) else {
            return Expr::Verbatim(format!("/* {}.{}() */ 0", c.alias, c.fn_name));
        };
        if contract.retval.is_none() {
            return Expr::Verbatim(format!(
                "/* {}.{}(): no deterministic contract */ 0",
                c.alias, c.fn_name
            ));
        }
        let call = self.declared_call(c);
        match cx {
            Cx::Bool => Expr::binary(BinOp::Ne, call, Expr::Int(0)),
            Cx::Int => call,
        }
    }

    /// The call to a contracted export's declared function (see
    /// [`pancake_function`]), its arguments rendered.
    fn declared_call(&self, c: &CExpr) -> Expr {
        Expr::Call {
            name: format!("{}_{}", c.alias, c.fn_name),
            args: c.args.iter().map(|a| self.expr(a, Cx::Int)).collect(),
        }
    }
}

/// The context the operands of `op` are read in: boolean for the logical
/// operators, integer for every other.
fn operand_cx(op: BinaryOp) -> Cx {
    match op {
        BinaryOp::And | BinaryOp::Or => Cx::Bool,
        _ => Cx::Int,
    }
}

impl From<BinaryOp> for BinOp {
    fn from(op: BinaryOp) -> Self {
        match op {
            BinaryOp::Add => BinOp::Add,
            BinaryOp::Sub => BinOp::Sub,
            BinaryOp::Mul => BinOp::Mul,
            BinaryOp::Div => BinOp::Div,
            BinaryOp::Mod => BinOp::Mod,
            BinaryOp::Eq => BinOp::Eq,
            BinaryOp::Ne => BinOp::Ne,
            BinaryOp::Lt => BinOp::Lt,
            BinaryOp::Le => BinOp::Le,
            BinaryOp::Gt => BinOp::Gt,
            BinaryOp::Ge => BinOp::Ge,
            BinaryOp::And => BinOp::And,
            BinaryOp::Or => BinOp::Or,
            BinaryOp::BitAnd => BinOp::BitAnd,
            BinaryOp::BitOr => BinOp::BitOr,
            BinaryOp::BitXor => BinOp::BitXor,
            BinaryOp::Shl => BinOp::Shl,
            BinaryOp::Shr => BinOp::Shr,
        }
    }
}
