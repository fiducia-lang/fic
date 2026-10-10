//! Expressions, resolved: a variable is the declaration it denotes, a call
//! the foreign function it reaches, `m.vaddr` the mapping.
//!
//! The forms are the parse tree's own ([`ast::ExprKind`]), in the
//! [`Resolved`] phase. A struct field stays a name: choosing it needs the
//! base's type, which is `tast`'s (as rustc resolves fields in typeck).
//!
//! [`lower`] resolves an AST expression against a [`Scope`]: the system
//! consts for a const's value, a body's frames for a body.

use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, Type};
use crate::error::Diagnostic;

use super::id::{ConstId, GlobalId, ImportId, LocalId, MappingId, ModuleId};
use super::{Resolved, TypeRef};

/// An expression: the tree's [`ast::Expr`] in the [`Resolved`] phase.
pub type Expr = ast::Expr<Resolved>;

/// The expression forms, resolved.
pub type ExprKind = ast::ExprKind<Resolved>;

/// A call, resolved.
pub type Call = ast::CExpr<Resolved>;

/// What a variable name denotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VarRef {
    /// A variable of the enclosing process or event body.
    Local(LocalId),
    /// A global of the enclosing program.
    Global(GlobalId),
    /// A system const.
    Const(ConstId),
}

/// What a call reaches.
#[derive(Debug, Clone, Serialize)]
pub enum Callee {
    /// A function fic has read.
    Foreign(ForeignFnRef),
    /// A function of an import whose language fic does not read yet: the
    /// alias is known, the function is not.
    Unread {
        /// The import.
        import: ImportId,
        /// The function's name as written.
        name: String,
    },
}

/// A foreign function: its file, and its position in that file's
/// [`ForeignModule::ffi`](crate::foreign::ForeignModule::ffi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
        ast::ExprKind::Vaddr(never) => match *never {},
        ast::ExprKind::Lit(lit) => ExprKind::Lit(lit.clone()),
        ast::ExprKind::Var(name) => match scope.var(name) {
            Some(var) => ExprKind::Var(var),
            None if scope.mapping(name).is_some() => {
                let message = format!("mapping '{name}' is not a value; use '{name}.vaddr'");
                return fail(scope, errors, &message, &e.span);
            }
            None => return fail(scope, errors, &scope.undeclared(name), &e.span),
        },
        ast::ExprKind::Field { expr, field } => match mapping_base(expr, scope) {
            Some(m) if field == "vaddr" => ExprKind::Vaddr(m),
            Some(_) => {
                let message = format!("'{field}' is not a field of a mapping; only 'vaddr' is");
                return fail(scope, errors, &message, &e.span);
            }
            None => ExprKind::Field {
                expr: Box::new(lower(expr, scope, errors)?),
                field: field.clone(),
            },
        },
        ast::ExprKind::Call(c) => return call(c, scope, errors),
        ast::ExprKind::Sizeof(ty) => match scope.type_ref(ty) {
            Ok(ty) => ExprKind::Sizeof(ty),
            Err(message) => return fail(scope, errors, &message, &e.span),
        },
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
    let callee = scope.callee(&c.callee.alias, &c.callee.fn_name);
    let args: Vec<_> = c.args.iter().map(|a| lower(a, scope, errors)).collect();
    let callee = match callee {
        Ok(callee) => callee,
        Err(message) => return fail(scope, errors, &message, &c.span),
    };
    Some(Expr {
        kind: ExprKind::Call(Call {
            callee,
            args: args.into_iter().collect::<Option<_>>()?,
            span: c.span.clone(),
        }),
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
        scope.file().to_owned(),
    ));
    None
}
