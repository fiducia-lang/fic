//! Process AST nodes for the Fiducia language.
//!
//! A *process* is the orchestration layer of a Fiducia protection
//! domain — a CSP-style algebraic expression composed from events,
//! guards, choices, and sequential composition. Following `CoreFi`
//! paper §4.2:
//!
//! ```text
//! Process ρ ::= Ω                       divergence
//!            | Skip                     successful termination
//!            | evnt → ρ                 event prefixing
//!            | [b: B] ρ                 guarded process
//!            | ρ₁ □ ρ₂                  external choice
//!            | (ρ₁ □ ρ₂) default ρd     default external choice
//!            | ρ₁ ; ρ₂                  sequential composition
//!            | μX. ρ                    recursion (modeled as named
//!                                       processes that recurse by
//!                                       name)
//! ```
//!
//! Processes appear in `.fi` files as flat declarations with the `proc`
//! keyword:
//!
//! ```text
//! proc Notified()      { irq?159 -> Handle_eth(); Notified(); }
//! proc Handle_eth()    { handle_irq -> Dispatch(); }
//! proc Dispatch()      { [rx] receive -> Skip [] [!rx] cleanup -> Skip; }
//! proc Reply(pkt: int) { [pass] o2d!pkt -> Skip [] [!pass] handle_ping -> Skip; }
//! ```
//!
//! Every process referenced (`Handle_eth`, `Dispatch`) is declared in
//! the same file; `receive`, `cleanup`, `handle_irq`, `handle_ping`
//! are computation events declared as `evt` declarations, and `irq`,
//! `o2d` are channel names from the surrounding `.fis`.
//!
//! Language reference: [Process Definitions](https://fiducia-lang.github.io/docs/lang-spec/items/process-blocks.html).

use serde::Serialize;
use std::ops::Range;

use crate::ast;
use crate::typ::scope::Scope;
use crate::typ::typ::{InferTy, Typ};

use super::event::Event;
use super::expr::Expr;
use super::statement::VarDecl;

/// One `platform.entry` pair from a process's `@bind(...)` annotation.
///
/// Maps the process to a platform's kernel entry point (e.g.
/// `microkit.notified`). `fic` only *records* these — resolving them to a
/// concrete entry point, and rejecting unknown or conflicting targets, is the
/// project layer's job (`fire`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BindAnnotation {
    /// Platform namespace (e.g. `microkit`, `cheri`).
    pub platform: String,
    /// Entry point name within the platform (e.g. `notified`).
    pub entry: String,
    /// Byte span of the `platform.entry` pair in the source.
    pub span: Range<usize>,
}

impl From<ast::BindAnnotation> for BindAnnotation {
    fn from(value: ast::BindAnnotation) -> Self {
        Self {
            platform: value.platform,
            entry: value.entry,
            span: value.span,
        }
    }
}

/// A named process declaration: `@bind(...)?  proc Name(params) { body }`.
#[derive(Debug, Clone)]
pub struct ProcessDecl {
    /// Process name (`UpperCamelCase` by convention).
    pub name: String,
    /// Parameter list. By convention processes carry at most a
    /// single parameter, but the AST allows any number.
    pub params: Vec<(Typ, String)>,
    /// Process body — a single process expression. Sequential
    /// composition (`;`) inside the body is captured by [`Process::Seq`].
    pub body: Process,
    /// Platform entry-point bindings from a single `@bind(...)` annotation
    /// (empty if absent). A process with no binding is *internal* — not
    /// directly callable by the kernel. `fic` records these only; resolving
    /// them is deferred to the project layer (`fire`).
    pub binds: Vec<BindAnnotation>,
    /// Byte span of the `proc ... { ... }` declaration. A preceding
    /// `@bind(...)` annotation is not included; like the other declaration
    /// spans, whitespace consumed before the keyword is.
    pub span: Range<usize>,
}

impl From<ast::ProcessDecl> for ProcessDecl {
    fn from(value: ast::ProcessDecl) -> Self {
        ProcessDecl {
            name: value.name,
            params: value
                .params
                .iter()
                .map(|p| (p.0.clone().into(), p.1.clone()))
                .collect(),
            body: value.body.into(),
            binds: value.binds.iter().map(|b| b.clone().into()).collect(),
            span: value.span,
        }
    }
}

/// A process expression.
#[derive(Debug, Clone)]
pub enum Process {
    /// Successful termination.
    Skip,
    /// Divergence (Ω): infinite-loop terminal.
    Div,
    /// `evnt -> ρ` — event prefix.
    Prefix(Event, Box<Process>),
    /// `ρ₁ ; ρ₂ ; ... ; ρₙ` — sequential composition.
    Seq(Vec<Process>),
    /// `ρ₁ [] ρ₂ [] ... ρₙ` — external choice, with an optional
    /// `default` arm taken when no branch's guard succeeds.
    Choice {
        /// The guarded branches.
        branches: Vec<Process>,
        /// The fallback when no branch's guard succeeds. `None` means
        /// the choice has no default arm.
        default: Option<Box<Process>>,
    },
    /// `[guard] ρ` — guarded process.
    Guard(Expr, Box<Process>),
    /// `Name(args)?` — reference to another process, by name.
    ProcessRef {
        /// Target name.
        name: String,
        /// Argument identifiers (will become `Vec<Expr>` with the expression grammar).
        params: Vec<Expr>,
        /// Byte span of the reference, for diagnostics.
        span: Range<usize>,
    },
    /// A local variable declaration inside a process body: `ident ':' Type ';'`.
    /// Assignments and external calls are not permitted in process bodies —
    /// side effects belong exclusively in `evt` declarations.
    Decl(VarDecl),
}

impl From<ast::Process> for Process {
    fn from(value: ast::Process) -> Self {
        match value {
            ast::Process::Skip => Process::Skip,
            ast::Process::Div => Process::Div,
            ast::Process::Prefix(e, p) => Process::Prefix(e.into(), Box::new((*p).into())),
            ast::Process::Seq(s) => Process::Seq(s.iter().map(|p| p.clone().into()).collect()),
            ast::Process::Choice { branches, default } => Process::Choice {
                branches: branches.iter().map(|p| p.clone().into()).collect(),
                default: default.map(|p| Box::new((*p).into())),
            },
            ast::Process::Guard(e, p) => Process::Guard(e.into(), Box::new((*p).into())),
            ast::Process::ProcessRef { name, params, span } => Process::ProcessRef {
                name,
                params: params
                    .iter()
                    .map(|p| Expr {
                        kind: super::ExprKind::Var(p.clone()),
                        ty: Typ::Unknown(InferTy::Unknown),
                        span: Range { start: 0, end: 0 },
                    })
                    .collect(),
                span,
            },
            ast::Process::Decl(v) => Process::Decl(v.into()),
        }
    }
}

impl Process {
    /// Every [`Process::Decl`] in the body, in source order.
    pub fn decls(&self) -> Vec<&VarDecl> {
        let mut out = Vec::new();
        self.push_decls(&mut out);
        out
    }

    fn push_decls<'a>(&'a self, out: &mut Vec<&'a VarDecl>) {
        match self {
            Process::Decl(v) => out.push(v),
            Process::Prefix(_, rest) | Process::Guard(_, rest) => rest.push_decls(out),
            Process::Seq(parts) => {
                for q in parts {
                    q.push_decls(out);
                }
            }
            Process::Choice { branches, default } => {
                for b in branches {
                    b.push_decls(out);
                }
                if let Some(d) = default {
                    d.push_decls(out);
                }
            }
            Process::Skip | Process::Div | Process::ProcessRef { .. } => {}
        }
    }
}
