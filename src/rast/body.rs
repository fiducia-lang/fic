//! Process and event bodies, resolved, and their variables: [`Bodies`],
//! which `rast::build` returns beside the declarations and typing
//! consumes.
//!
//! Each body owns one table of its variables, [`BodyVar`]s indexed by
//! `BodyVarId`: a process's parameters, `x: T;` declarations and receive
//! binders (its proc vars); an event's carriers and declarations (its evt
//! vars). A use refers to its entry, so a backend allocates one slot per
//! entry, and two variables of one name in
//! different scopes are two entries.
//!
//! # Scopes
//!
//! A body's names are looked up in its frames, innermost first, then the
//! program's locals, then the system's consts. Event and process scopes
//! are disjoint: a process value reaches an event only through a carrier.
//!
//! - A process's parameters are in scope for its whole body; a `x: T;`
//!   from there to the end of its sequence; a receive binder `c?x` for the
//!   prefix's continuation only, so it is gone at the `;`.
//! - Each branch of a choice starts from the same frames: a sibling's
//!   binder is invisible.
//! - A reference `P(args)` resolves its arguments where it is written and
//!   does not enter `P`: a binder reaches a helper only as an argument.
//! - An event's carriers are in scope for its whole body and read-only;
//!   its `x: T;` from there to the end.
//!
//! Redeclaring a name of the same body that is still in scope is an
//! error; shadowing a local, a mapping or a system const is a warning.

use std::mem::take;
use std::ops::Range;

use serde::Serialize;

use crate::ast::{self, CommKind, IrqKind, Statement, Type};
use crate::base::{
    BodyVarId, BodyVarKind, ChanId, DbgArg, Entry, EventDecl, EventId, IdVec, PdId, ProcId,
    ProcessDecl, TypeRef, VarRef,
};
use crate::error::Diagnostic;

use super::desugar::otherwise;
use super::expr::{call, fail, lower, Scope};
use super::scope::{BodyScope, Outer};
use super::Expr;

/// Every body of a project: one [`Body`] per program, by the
/// program's id.
pub type Bodies = IdVec<PdId, Body>;

/// A program's code: its events and processes, each its signature beside
/// its body, and its entry points.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Body {
    /// Each event, in source order.
    pub events: IdVec<EventId, EventBody>,
    /// Each process, in source order.
    pub processes: IdVec<ProcId, ProcBody>,
    /// Platform entry points, each bound to its process.
    pub entries: Vec<Entry>,
}

/// An event: its signature, variables and statements.
#[derive(Debug, Clone, Serialize)]
pub struct EventBody {
    /// Its signature.
    pub sig: EventDecl,
    /// Every variable: the carriers, in order, then the declarations in source order.
    pub body_vars: IdVec<BodyVarId, BodyVar>,
    /// The statements.
    pub body: Vec<Stmt>,
}

/// A process: its signature, variables and term.
#[derive(Debug, Clone, Serialize)]
pub struct ProcBody {
    /// Its signature.
    pub sig: ProcessDecl,
    /// Every variable: the parameters, in order, then `x: T;` declarations and
    /// receive binders in source order.
    pub body_vars: IdVec<BodyVarId, BodyVar>,
    /// The process term.
    pub body: Proc,
}

/// A variable of one body.
#[derive(Debug, Clone, Serialize)]
pub struct BodyVar {
    /// Its name.
    pub name: String,
    /// Its declared type; `None` for a parameter or carrier, whose type is
    /// its signature's, and for a receive binder, whose type is its
    /// channel's payload.
    pub ty: Option<TypeRef>,
    /// What declared it.
    pub kind: BodyVarKind,
    /// Byte span of the declaration.
    pub span: Range<usize>,
}

/// A process term.
#[derive(Debug, Clone, Serialize)]
pub enum Proc {
    /// Successful termination.
    Skip,
    /// Divergence.
    Div,
    /// `c -> ρ`.
    Prefix(Event, Box<Proc>),
    /// `ρ₁ ; ... ; ρₙ`.
    Seq(Vec<Proc>),
    /// `ρ₁ [] ... [] ρₙ`. A `default` arm is one more branch, guarded by
    /// the negation of the others' conditions (`desugar.rs`).
    Choice(Vec<Proc>),
    /// `[g] ρ`.
    Guard(Expr, Box<Proc>),
    /// `Name(args)`: a reference to a process of the same program.
    Ref {
        /// The process.
        process: ProcId,
        /// The arguments, one per parameter.
        args: Vec<VarRef>,
        /// Byte span of the reference.
        span: Range<usize>,
    },
    /// `x: T;`: declares the body var.
    Decl(BodyVarId),
}

/// The event a prefix fires.
#[derive(Debug, Clone, Serialize)]
pub enum Event {
    /// A computation event `e` or `e.x.y`.
    Comp {
        /// The event.
        event: EventId,
        /// The carriers passed at the use, one per declared carrier.
        carriers: Vec<VarRef>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// A channel event.
    Comm(Comm),
    /// `irq?N` / `irq!N`.
    Irq {
        /// The IRQ number.
        irq: u32,
        /// Await or acknowledge.
        kind: IrqKind,
    },
}

/// A channel event.
#[derive(Debug, Clone, Serialize)]
pub enum Comm {
    /// `c!e`, or `c!`.
    Send {
        /// The channel.
        chan: ChanId,
        /// The payload, if any.
        expr: Option<Expr>,
        /// Byte span of the use.
        span: Range<usize>,
    },
    /// `c?x`, or `c?`.
    Recv {
        /// The channel.
        chan: ChanId,
        /// The binder, an entry of the process's `body_vars`, if any.
        binder: Option<BodyVarId>,
        /// Byte span of the use.
        span: Range<usize>,
    },
}

/// An event statement.
#[derive(Debug, Clone, Serialize)]
pub enum Stmt {
    /// `x: T;`: declares the body var.
    Decl(BodyVarId),
    /// `x = e;`.
    Assign {
        /// The variable written.
        target: VarRef,
        /// The value.
        rhs: Expr,
        /// Byte span of the statement.
        span: Range<usize>,
    },
    /// `alias.f(args);`, an [`ExprKind::Call`](super::ExprKind::Call).
    Call(Expr),
    /// `dbg(args);`: no argument calls a function.
    Dbg {
        /// The arguments, in order.
        args: Vec<DbgArg<Expr>>,
        /// Byte span of the statement.
        span: Range<usize>,
    },
}

/// Lower `ast`'s body, its parameters its first body vars.
pub(super) fn process(
    ast: &ast::ProcessDecl,
    entry: bool,
    outer: &Outer<'_, '_>,
    errors: &mut Vec<Diagnostic>,
) -> ProcBody {
    let context = format!("process '{}': ", ast.name);
    let mut w = Walker::new(outer, context, false, errors);
    if entry && !ast.params.is_empty() {
        w.error("an entry point takes no parameters", &ast.span);
    }
    let params = w.signature(&ast.params, BodyVarKind::Param, &ast.span, "parameter");
    let body = w.proc(&ast.body).unwrap_or(Proc::Skip);
    ProcBody {
        sig: ProcessDecl {
            name: ast.name.clone(),
            params,
            span: ast.span.clone(),
        },
        body_vars: take(&mut w.body_vars),
        body,
    }
}

/// Lower `ast`'s statements, its carriers its first body vars.
pub(super) fn event(
    ast: &ast::EvtDecl,
    outer: &Outer<'_, '_>,
    errors: &mut Vec<Diagnostic>,
) -> EventBody {
    let mut w = Walker::new(outer, format!("event '{}': ", ast.name), true, errors);
    let carriers = w.signature(&ast.carriers, BodyVarKind::Carrier, &ast.span, "carrier");
    let body = ast.body.iter().filter_map(|s| w.stmt(s)).collect();
    let prints = ast.body.iter().any(|s| matches!(s, Statement::Dbg(_)));
    let works = ast
        .body
        .iter()
        .any(|s| matches!(s, Statement::Assign(_) | Statement::Call(_)));
    if prints && !works {
        w.errors.push(Diagnostic::warn_at(
            format!(
                "{}only prints: the model leaves 'dbg' out, so there the event does \
                 nothing; put the 'dbg' in an event that does work",
                w.scope.context
            ),
            ast.span.clone(),
            outer.file,
        ));
    }
    EventBody {
        sig: EventDecl {
            name: ast.name.clone(),
            carriers,
            span: ast.span.clone(),
        },
        body_vars: take(&mut w.body_vars),
        body,
    }
}

/// One body's walk: its variable table, and the frames in scope.
struct Walker<'w, 'a, 's> {
    scope: BodyScope<'w, 'a, 's>,
    body_vars: IdVec<BodyVarId, BodyVar>,
    errors: &'w mut Vec<Diagnostic>,
}

impl<'w, 'a, 's> Walker<'w, 'a, 's> {
    fn new(
        outer: &'w Outer<'a, 's>,
        context: String,
        event: bool,
        errors: &'w mut Vec<Diagnostic>,
    ) -> Self {
        Self {
            scope: BodyScope {
                outer,
                context,
                event,
                frames: Vec::new(),
            },
            body_vars: IdVec::new(),
            errors,
        }
    }

    fn error(&mut self, message: &str, span: &Range<usize>) {
        fail::<()>(&self.scope, self.errors, message, span);
    }

    fn expr(&mut self, e: &ast::Expr) -> Option<Expr> {
        lower(e, &self.scope, self.errors)
    }

    /// The variable `name`, reported at `span` when it denotes none.
    fn var(&mut self, name: &str, span: &Range<usize>) -> Option<VarRef> {
        let var = self.scope.var(name);
        if var.is_none() {
            let message = self.scope.undeclared(name);
            self.error(&message, span);
        }
        var
    }

    /// A signature's variables, the body's first vars in order, each in
    /// scope for the whole body, typed by the signature.
    fn signature(
        &mut self,
        decls: &[(Type, String)],
        kind: BodyVarKind,
        span: &Range<usize>,
        what: &str,
    ) -> Vec<TypeRef> {
        let mut types = Vec::new();
        for (ty, name) in decls {
            match self.scope.type_ref(ty) {
                Ok(ty) => types.push(ty),
                Err(message) => self.error(&message, span),
            }
            let id = self.body_vars.push(BodyVar {
                name: name.clone(),
                ty: None,
                kind,
                span: span.clone(),
            });
            self.open(id, what);
        }
        types
    }

    /// Bring `body_vars[id]` into scope; `what` names it in diagnostics.
    fn open(&mut self, id: BodyVarId, what: &str) {
        let (name, span) = (
            self.body_vars[id].name.clone(),
            self.body_vars[id].span.clone(),
        );
        if self.scope.frames.iter().any(|(n, _)| *n == name) {
            let body = if self.scope.event { "event" } else { "process" };
            self.error(
                &format!("'{name}' is already declared in this {body}"),
                &span,
            );
        } else if let Some(kind) = self.scope.outer.shadowed(&name) {
            self.errors.push(Diagnostic::warn_at(
                format!(
                    "{}{what} '{name}' shadows {kind} '{name}'",
                    self.scope.context
                ),
                span.clone(),
                self.scope.outer.file,
            ));
        }
        self.scope.frames.push((name, id));
    }

    /// Declare a new variable of this body and bring it into scope.
    fn declare(
        &mut self,
        name: &str,
        ty: Option<&Type>,
        kind: BodyVarKind,
        span: &Range<usize>,
    ) -> BodyVarId {
        let ty = ty.and_then(|t| match self.scope.type_ref(t) {
            Ok(t) => Some(t),
            Err(message) => {
                self.error(&message, span);
                None
            }
        });
        let id = self.body_vars.push(BodyVar {
            name: name.to_owned(),
            ty,
            kind,
            span: span.clone(),
        });
        let what = if matches!(kind, BodyVarKind::Binder { .. }) {
            "receive binder"
        } else {
            "variable"
        };
        self.open(id, what);
        id
    }

    fn proc(&mut self, p: &ast::Process) -> Option<Proc> {
        Some(match p {
            ast::Process::Skip => Proc::Skip,
            ast::Process::Div => Proc::Div,
            ast::Process::Prefix(evt, rest) => {
                let mark = self.scope.frames.len();
                let event = self.event(evt);
                let rest = self.proc(rest);
                self.scope.frames.truncate(mark);
                Proc::Prefix(event?, Box::new(rest?))
            }
            ast::Process::Seq(items) => {
                let mark = self.scope.frames.len();
                let items: Vec<_> = items.iter().map(|q| self.proc(q)).collect();
                self.scope.frames.truncate(mark);
                Proc::Seq(items.into_iter().collect::<Option<_>>()?)
            }
            ast::Process::Choice { branches, default } => {
                let mark = self.scope.frames.len();
                let arm = |w: &mut Self, q: &ast::Process| {
                    let q = w.proc(q);
                    w.scope.frames.truncate(mark);
                    q
                };
                let branches: Vec<_> = branches.iter().map(|b| arm(self, b)).collect();
                let default = default.as_ref().map(|d| arm(self, d));
                let mut branches: Vec<Proc> = branches.into_iter().collect::<Option<_>>()?;
                if let Some(d) = default {
                    let guard = otherwise(&branches);
                    branches.push(Proc::Guard(guard, Box::new(d?)));
                }
                Proc::Choice(branches)
            }
            ast::Process::Guard(g, inner) => {
                let g = self.expr(g);
                let inner = self.proc(inner);
                Proc::Guard(g?, Box::new(inner?))
            }
            ast::Process::ProcessRef { name, params, span } => {
                let process = self.scope.outer.processes.get(name.as_str()).copied();
                let args: Vec<_> = params.iter().map(|a| self.var(a, span)).collect();
                let Some(process) = process else {
                    self.error(&format!("process '{name}' is not declared"), span);
                    return None;
                };
                let expected = self.scope.outer.arity.0[process];
                if params.len() != expected {
                    let found = params.len();
                    let message =
                        format!("process '{name}' takes {expected} argument(s), found {found}");
                    self.error(&message, span);
                    return None;
                }
                Proc::Ref {
                    process,
                    args: args.into_iter().collect::<Option<_>>()?,
                    span: span.clone(),
                }
            }
            ast::Process::Decl(v) => Proc::Decl(self.declare(
                &v.var_name,
                Some(&v.type_name),
                BodyVarKind::Decl,
                &v.span,
            )),
        })
    }

    /// The event a prefix fires. A receive declares its binder, left in
    /// scope for the caller to drop after the continuation.
    fn event(&mut self, evt: &ast::Event) -> Option<Event> {
        Some(match evt {
            ast::Event::CPEvent {
                name,
                carriers,
                span,
            } => {
                let event = self.scope.outer.events.get(name.as_str()).copied();
                let carriers: Vec<_> = carriers.iter().map(|a| self.var(a, span)).collect();
                let Some(event) = event else {
                    self.error(&format!("event '{name}' is not declared"), span);
                    return None;
                };
                let expected = self.scope.outer.arity.1[event];
                if carriers.len() != expected {
                    let found = carriers.len();
                    let message =
                        format!("event '{name}' expects {expected} carrier(s), found {found}");
                    self.error(&message, span);
                    return None;
                }
                Event::Comp {
                    event,
                    carriers: carriers.into_iter().collect::<Option<_>>()?,
                    span: span.clone(),
                }
            }
            ast::Event::CMEvent {
                channel,
                kind,
                span,
            } => {
                let Some(&chan) = self.scope.outer.names.chans.get(channel.as_str()) else {
                    self.error(&format!("channel '{channel}' is not declared"), span);
                    return None;
                };
                Event::Comm(match kind {
                    CommKind::Send { expr } => Comm::Send {
                        chan,
                        expr: match expr {
                            Some(e) => Some(self.expr(e)?),
                            None => None,
                        },
                        span: span.clone(),
                    },
                    CommKind::Recv { var } => Comm::Recv {
                        chan,
                        binder: var
                            .as_ref()
                            .map(|v| self.declare(v, None, BodyVarKind::Binder { chan }, span)),
                        span: span.clone(),
                    },
                })
            }
            ast::Event::IEVENT { irq, kind } => Event::Irq {
                irq: *irq,
                kind: *kind,
            },
        })
    }

    fn stmt(&mut self, s: &Statement) -> Option<Stmt> {
        Some(match s {
            Statement::Decl(v) => Stmt::Decl(self.declare(
                &v.var_name,
                Some(&v.type_name),
                BodyVarKind::EventDecl,
                &v.span,
            )),
            Statement::Assign(a) => {
                let target = self.var(&a.var_name, &a.span);
                let rhs = self.expr(&a.rhs);
                let target = target?;
                let read_only = match target {
                    VarRef::Body(id) if self.body_vars[id].kind == BodyVarKind::Carrier => {
                        Some(format!(
                            "cannot assign to carrier '{}' (carriers are read-only)",
                            a.var_name
                        ))
                    }
                    VarRef::Const(_) => Some(format!("cannot assign to constant '{}'", a.var_name)),
                    _ => None,
                };
                if let Some(message) = read_only {
                    self.error(&message, &a.span);
                    return None;
                }
                Stmt::Assign {
                    target,
                    rhs: rhs?,
                    span: a.span.clone(),
                }
            }
            Statement::Call(c) => Stmt::Call(call(c, &self.scope, self.errors)?),
            Statement::Dbg(d) => {
                let mut args = Vec::with_capacity(d.args.len());
                for arg in &d.args {
                    args.push(match arg {
                        ast::DbgArg::Text(t) => Some(DbgArg::Text(t.clone())),
                        ast::DbgArg::Expr(e) => match first_call(e) {
                            Some(c) => {
                                let message = format!(
                                    "dbg arguments must be free of side effects: \
                                     '{}.{}' is a call",
                                    c.alias, c.fn_name
                                );
                                self.error(&message, &c.span);
                                None
                            }
                            None => self.expr(e).map(DbgArg::Expr),
                        },
                    });
                }
                Stmt::Dbg {
                    args: args.into_iter().collect::<Option<_>>()?,
                    span: d.span.clone(),
                }
            }
        })
    }
}

/// The first call in `e`, if any.
fn first_call(e: &ast::Expr) -> Option<&ast::CExpr> {
    match &e.kind {
        ast::ExprKind::Call(c) => Some(c),
        ast::ExprKind::Lit(_) | ast::ExprKind::Var(_) | ast::ExprKind::Sizeof(_) => None,
        ast::ExprKind::Unary { operand, .. } => first_call(operand),
        ast::ExprKind::Binary { lhs, rhs, .. } => first_call(lhs).or_else(|| first_call(rhs)),
        ast::ExprKind::Field { expr, .. } | ast::ExprKind::Cast { expr, .. } => first_call(expr),
    }
}

/// A declaration owning a body's variable table.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{ChanId, Idx, LocalVarId, MappingId, PdId};
    use crate::error::Diagnostics;
    use crate::rast::env::{built, built_with};
    use crate::rast::{ExprKind, Rast};

    const FIS: &str = "const K: int = 1;
        MemoryRegion mr(0x1000);
        ProtectionDomain a(1);
        ProtectionDomain b(2);
        Chan c = a <-> b;";

    /// Program `a` with the entry points around `rest`, its import `x.pnk`
    /// exporting `f`.
    fn program(rest: &str) -> Result<(Rast, Diagnostics), Diagnostics> {
        let src = format!(
            r#"import "x.pnk" as x;
            Mapping m(mr, "rw");
            g: int;
            @bind(microkit.init)
            proc Init() {{ Skip; }}
            @bind(microkit.notified)
            proc Notified() {{ Skip; }}
            {rest}"#
        );
        built_with(
            FIS,
            &[("a", &src)],
            &[("x.pnk", "export fun 1 f(1 x) { return x; }")],
        )
    }

    fn errors(rest: &str) -> String {
        program(rest).expect_err("rejected").to_string()
    }

    /// The body of process `name`, and its signature's parameter count.
    fn proc<'r>(bodies: &'r Bodies, name: &str) -> &'r ProcBody {
        let (_, body) = bodies[PdId::new(0)]
            .processes
            .iter_enumerated()
            .find(|(_, q)| q.sig.name == name)
            .expect("declared");
        body
    }

    #[test]
    fn a_binder_passed_to_a_helper_is_its_argument() {
        let (Rast { bodies, .. }, _) = program(
            "proc P() { c?v -> Helper(v); }
             proc Helper(w: byte) { e.w -> Skip; }
             evt e.|p: byte|: x.f(p);",
        )
        .expect("builds");
        let p = proc(&bodies, "P");
        let v = BodyVarId::new(0);
        assert_eq!(
            p.body_vars[v].kind,
            BodyVarKind::Binder {
                chan: ChanId::new(0)
            }
        );
        let Proc::Prefix(Event::Comm(Comm::Recv { binder, .. }), rest) = &p.body else {
            panic!("c?v -> ...: {:?}", p.body);
        };
        assert_eq!(*binder, Some(v));
        assert!(matches!(&**rest, Proc::Ref { args, .. } if args == &[VarRef::Body(v)]));
        let helper = proc(&bodies, "Helper");
        let Proc::Prefix(Event::Comp { carriers, .. }, _) = &helper.body else {
            panic!("e.w -> Skip");
        };
        // The parameter is the body's first var.
        assert_eq!(carriers, &[VarRef::Body(BodyVarId::new(0))]);
        assert_eq!(helper.body_vars[BodyVarId::new(0)].kind, BodyVarKind::Param);
    }

    #[test]
    fn a_binder_is_gone_at_the_semicolon() {
        let e = errors("proc P() { c?v -> Skip; e.v -> Skip; } evt e.|p: byte|: x.f(p);");
        assert!(
            e.contains("process 'P': variable 'v' is not declared"),
            "{e}"
        );
    }

    #[test]
    fn a_helper_does_not_see_its_callers_binder() {
        let e =
            errors("proc P() { c?v -> H(); } proc H() { e.v -> Skip; } evt e.|p: byte|: x.f(p);");
        assert!(
            e.contains("process 'H': variable 'v' is not declared"),
            "{e}"
        );
    }

    #[test]
    fn sibling_branches_bind_the_same_name_twice() {
        let (Rast { bodies, .. }, warnings) = program(
            "proc P() { [g > 0] c?v -> e.v -> Skip [] [g == 0] c?v -> e.v -> Skip; }
             evt e.|p: byte|: x.f(p);",
        )
        .expect("builds");
        assert!(warnings.is_empty());
        assert_eq!(proc(&bodies, "P").body_vars.len(), 2);
    }

    #[test]
    fn a_local_is_in_scope_for_the_rest_of_its_sequence() {
        let (Rast { bodies, .. }, _) =
            program("proc P() { t: int; [t > 0] Skip; }").expect("builds");
        let p = proc(&bodies, "P");
        let Proc::Seq(items) = &p.body else {
            panic!("a sequence");
        };
        let Proc::Guard(g, _) = &items[1] else {
            panic!("[t > 0] Skip");
        };
        let ExprKind::Binary { lhs, .. } = &g.kind else {
            panic!("t > 0");
        };
        assert!(matches!(lhs.kind, ExprKind::Var(VarRef::Body(t)) if t == BodyVarId::new(0)));
    }

    #[test]
    fn redeclaring_in_scope_is_an_error() {
        let e = errors("proc P() { t: int; t: int; Skip; }");
        assert!(
            e.contains("process 'P': 't' is already declared in this process"),
            "{e}"
        );
    }

    #[test]
    fn an_entry_point_takes_no_parameters() {
        let src = "@bind(microkit.init)
            proc Init(k: int) { Skip; }
            @bind(microkit.notified)
            proc Notified() { Skip; }";
        let e = built(FIS, &[("a", src)]).expect_err("rejected").to_string();
        assert!(
            e.contains("process 'Init': an entry point takes no parameters"),
            "{e}"
        );
    }

    #[test]
    fn a_process_call_passes_one_argument_per_parameter() {
        let e = errors("proc P() { Q(); } proc Q(k: int) { Skip; }");
        assert!(
            e.contains("process 'P': process 'Q' takes 1 argument(s), found 0"),
            "{e}"
        );
        program("proc P() { t: int; Q(t); } proc Q(k: int) { Skip; }").expect("arity matches");
    }

    #[test]
    fn an_event_prefix_names_one_variable_per_carrier() {
        let e = errors("proc P() { t: int; e.t.t -> Skip; } evt e.|n: int|: g = n;");
        assert!(
            e.contains("process 'P': event 'e' expects 1 carrier(s), found 2"),
            "{e}"
        );
        program("proc P() { t: int; e.t -> Skip; } evt e.|n: int|: g = n;").expect("arity matches");
    }

    #[test]
    fn an_event_sees_only_its_carriers() {
        let e = errors("proc P() { c?v -> e -> Skip; } evt e: x.f(v);");
        assert!(
            e.contains("event 'e': variable 'v' is not declared (process 'P' declares 'v'"),
            "{e}"
        );
    }

    #[test]
    fn carriers_and_consts_are_read_only() {
        let e = errors("evt e.|p: int|: p = 1;");
        assert!(e.contains("event 'e': cannot assign to carrier 'p'"), "{e}");
        let e = errors("evt e: K = 1;");
        assert!(
            e.contains("event 'e': cannot assign to constant 'K'"),
            "{e}"
        );
    }

    #[test]
    fn an_event_assigns_its_locals_and_the_globals() {
        let (Rast { bodies, .. }, _) = program("evt e: { t: int; t = g; g = t; }").expect("builds");
        let e = &bodies[PdId::new(0)].events[EventId::new(0)];
        let targets: Vec<_> = e
            .body
            .iter()
            .filter_map(|s| match s {
                Stmt::Assign { target, .. } => Some(*target),
                _ => None,
            })
            .collect();
        assert_eq!(
            targets,
            [
                VarRef::Body(BodyVarId::new(0)),
                VarRef::Local(LocalVarId::new(0))
            ]
        );
    }

    #[test]
    fn a_mapping_is_a_value_only_as_its_vaddr_or_paddr() {
        let (Rast { bodies, .. }, _) = program("evt e: g = m.vaddr;").expect("builds");
        let e = &bodies[PdId::new(0)].events[EventId::new(0)];
        let Stmt::Assign { rhs, .. } = &e.body[0] else {
            panic!("g = m.vaddr");
        };
        assert!(matches!(rhs.kind, ExprKind::Vaddr(m) if m == MappingId::new(0)));
        let (Rast { env, bodies }, _) = program("evt e: g = m.paddr;").expect("builds");
        let body = &bodies[PdId::new(0)].events[EventId::new(0)];
        let Stmt::Assign { rhs, .. } = &body.body[0] else {
            panic!("g = m.paddr");
        };
        assert!(matches!(rhs.kind, ExprKind::Paddr(m) if m == MappingId::new(0)));
        assert_eq!(env.mappings[MappingId::new(0)].pd, PdId::new(0));
        assert!(env.mappings[MappingId::new(0)].paddr_read);
        let e = errors("evt e: g = m.size;");
        assert!(
            e.contains("'size' is not a field of a mapping; only 'vaddr' and 'paddr' are"),
            "{e}"
        );
        let e = errors("evt e: g = m;");
        assert!(
            e.contains("event 'e': mapping 'm' is not a value; use 'm.vaddr'"),
            "{e}"
        );
    }

    #[test]
    fn a_channel_is_a_value_only_as_its_ready() {
        let (Rast { bodies, .. }, _) =
            program("proc P() { [c.ready] Notified(); }").expect("builds");
        let Proc::Guard(g, _) = &proc(&bodies, "P").body else {
            panic!("[c.ready] Notified()");
        };
        assert!(matches!(g.kind, ExprKind::Ready(c) if c == ChanId::new(0)));
        let e = errors("proc P() { [c.size] Notified(); }");
        assert!(
            e.contains("'size' is not a field of a channel; only 'ready' is"),
            "{e}"
        );
    }

    #[test]
    fn an_event_that_only_prints_warns() {
        let (Rast { .. }, warnings) =
            program(r#"evt say: dbg("hi"); evt tick: { dbg("tick"); g = g + 1; }"#)
                .expect("builds: printing alone is not an error");
        let w = warnings.to_string();
        assert!(w.contains("event 'say': only prints"), "{w}");
        assert!(!w.contains("event 'tick'"), "{w}");
    }

    #[test]
    fn shadowing_a_global_a_mapping_or_a_const_warns() {
        let (Rast { .. }, warnings) = program("proc P(g: int) { m: int; c?K -> Skip; }")
            .expect("builds: shadowing is not an error");
        let w = warnings.to_string();
        assert!(
            w.contains("process 'P': parameter 'g' shadows local variable 'g'"),
            "{w}"
        );
        assert!(
            w.contains("process 'P': variable 'm' shadows mapping 'm'"),
            "{w}"
        );
        assert!(
            w.contains("process 'P': receive binder 'K' shadows constant 'K'"),
            "{w}"
        );
    }
}
