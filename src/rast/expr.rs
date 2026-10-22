//! Expressions, resolved: a variable is the declaration it denotes, a call
//! the foreign function it reaches, `m.vaddr` and `m.paddr` the mapping.
//!
//! A struct field stays a name: choosing it needs the base's type.
//!
//! `lower` resolves an AST expression against a `Scope`: the system
//! consts for a const's value, a body's frames for a body.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, BinaryOp, Lit, Type, UnaryOp};
use crate::error::Diagnostic;

use super::id::{BodyVarId, ConstId, ImportId, LocalVarId, MappingId, ModuleId};
use super::TypeRef;

/// An expression.
#[derive(Debug, Clone, Serialize)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Byte span in its file.
    pub span: Range<usize>,
}

/// The expression forms.
#[derive(Debug, Clone, Serialize)]
pub enum ExprKind {
    /// A literal.
    Lit(Lit),
    /// A variable or const.
    Var(VarRef),
    /// `m.vaddr`: a mapping's virtual address, which fic's layout chose.
    Vaddr(MappingId),
    /// `m.paddr`: the physical address of a mapping's region, which may be
    /// known only at boot and is patched in at load time.
    Paddr(MappingId),
    /// `alias.f(args)`.
    Call {
        /// What is called.
        callee: Callee,
        /// Arguments, in order.
        args: Vec<Expr>,
    },
    /// `sizeof(T)`.
    Sizeof(TypeRef),
    /// `expr as T`.
    Cast {
        /// The value converted.
        expr: Box<Expr>,
        /// The type it becomes.
        ty: TypeRef,
    },
    /// `-e`, `!e`, `~e`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left-hand side.
        lhs: Box<Expr>,
        /// Right-hand side.
        rhs: Box<Expr>,
    },
    /// `base.name` on a struct value.
    Field {
        /// The struct value.
        base: Box<Expr>,
        /// The field, by name.
        name: String,
    },
}

/// What a variable name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarRef {
    /// A body variable of the enclosing process or event.
    Body(BodyVarId),
    /// A local variable of the enclosing program.
    Local(LocalVarId),
    /// A system const.
    Const(ConstId),
}

/// What a call reaches: a function fic has read. Every call resolves to
/// one, or the build fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Callee {
    /// The import the call is written through: its alias names the
    /// function in contracts and in the model.
    pub import: ImportId,
    /// The function.
    pub function: ForeignFnRef,
}

/// A foreign function: its file, and its position in that file's
/// [`ForeignModule::ffi`](crate::foreign::ForeignModule::ffi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct ForeignFnRef {
    /// The imported file.
    pub module: ModuleId,
    /// Index into the file's functions.
    pub index: u32,
}

/// What an expression's names can denote where it is written, and where
/// to report the ones that denote nothing.
pub(super) trait Scope {
    /// The variable or const `name`.
    fn var(&self, name: &str) -> Option<VarRef>;
    /// The mapping `name`.
    fn mapping(&self, name: &str) -> Option<MappingId>;
    /// A read of mapping `m`'s `.paddr`; a constant cannot read one.
    fn paddr_read(&self, _m: MappingId) {}
    /// The function `alias.name`; `Err` says why it does not resolve.
    fn callee(&self, alias: &str, name: &str) -> Result<Callee, String>;
    /// `ty` with its names resolved; `Err` says which does not.
    fn type_ref(&self, ty: &Type) -> Result<TypeRef, String>;
    /// Why `name` denotes no variable.
    fn undeclared(&self, name: &str) -> String {
        format!("variable '{name}' is not declared")
    }
    /// The file diagnostics point into.
    fn file(&self) -> &str;
    /// What every diagnostic is prefixed with: `process 'P': `, ...
    fn context(&self) -> &str;
}

/// Resolve `e` in `scope`. Each name that does not resolve is reported to
/// `errors`, and the expression is then `None`.
pub(super) fn lower(
    e: &ast::Expr,
    scope: &impl Scope,
    errors: &mut Vec<Diagnostic>,
) -> Option<Expr> {
    let kind = match &e.kind {
        ast::ExprKind::Lit(lit) => ExprKind::Lit(lit.clone()),
        ast::ExprKind::Var(name) => match scope.var(name) {
            Some(var) => ExprKind::Var(var),
            None if scope.mapping(name).is_some() => {
                let message = format!(
                    "mapping '{name}' is not a value; use '{name}.vaddr' or '{name}.paddr'"
                );
                return fail(scope, errors, &message, &e.span);
            }
            None => return fail(scope, errors, &scope.undeclared(name), &e.span),
        },
        ast::ExprKind::Field { expr, field } => match mapping_base(expr, scope) {
            Some(m) if field == "vaddr" => ExprKind::Vaddr(m),
            Some(m) if field == "paddr" => {
                scope.paddr_read(m);
                ExprKind::Paddr(m)
            }
            Some(_) => {
                let message =
                    format!("'{field}' is not a field of a mapping; only 'vaddr' and 'paddr' are");
                return fail(scope, errors, &message, &e.span);
            }
            None => ExprKind::Field {
                base: Box::new(lower(expr, scope, errors)?),
                name: field.clone(),
            },
        },
        ast::ExprKind::Call(c) => return call(c, scope, errors),
        ast::ExprKind::Sizeof(ty) => match scope.type_ref(ty) {
            Ok(ty) => ExprKind::Sizeof(ty),
            Err(message) => return fail(scope, errors, &message, &e.span),
        },
        ast::ExprKind::Cast { expr, ty } => match scope.type_ref(ty) {
            Ok(ty) => ExprKind::Cast {
                expr: Box::new(lower(expr, scope, errors)?),
                ty,
            },
            Err(message) => return fail(scope, errors, &message, &e.span),
        },
        // A negated literal is one literal: `-128` is `Lit::Int(-128)`.
        ast::ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } if matches!(operand.kind, ast::ExprKind::Lit(Lit::Int(_))) => {
            let ast::ExprKind::Lit(Lit::Int(v)) = &operand.kind else {
                unreachable!("a decimal literal")
            };
            ExprKind::Lit(Lit::Int(
                v.checked_neg().expect("a parsed numeral is below i64::MAX"),
            ))
        }
        ast::ExprKind::Unary { op, operand } => ExprKind::Unary {
            op: *op,
            operand: Box::new(lower(operand, scope, errors)?),
        },
        ast::ExprKind::Binary { op, lhs, rhs } => {
            let lhs = lower(lhs, scope, errors);
            let rhs = lower(rhs, scope, errors);
            ExprKind::Binary {
                op: *op,
                lhs: Box::new(lhs?),
                rhs: Box::new(rhs?),
            }
        }
    };
    Some(Expr {
        kind,
        span: e.span.clone(),
    })
}

/// Resolve the call `alias.f(args)` in `scope`, as [`lower`].
pub(super) fn call(
    c: &ast::CExpr,
    scope: &impl Scope,
    errors: &mut Vec<Diagnostic>,
) -> Option<Expr> {
    let callee = scope.callee(&c.alias, &c.fn_name);
    let args: Vec<_> = c.args.iter().map(|a| lower(a, scope, errors)).collect();
    let callee = match callee {
        Ok(callee) => callee,
        Err(message) => return fail(scope, errors, &message, &c.span),
    };
    Some(Expr {
        kind: ExprKind::Call {
            callee,
            args: args.into_iter().collect::<Option<_>>()?,
        },
        span: c.span.clone(),
    })
}

/// The mapping `base` names, when it is a bare name that denotes no
/// variable but a mapping.
fn mapping_base(base: &ast::Expr, scope: &impl Scope) -> Option<MappingId> {
    match &base.kind {
        ast::ExprKind::Var(name) if scope.var(name).is_none() => scope.mapping(name),
        _ => None,
    }
}

/// Report `message` at `span`, prefixed with the scope's context; the
/// expression does not resolve.
pub(super) fn fail<T>(
    scope: &impl Scope,
    errors: &mut Vec<Diagnostic>,
    message: &str,
    span: &Range<usize>,
) -> Option<T> {
    errors.push(Diagnostic::at(
        format!("{}{message}", scope.context()),
        span.clone(),
        scope.file(),
    ));
    None
}
