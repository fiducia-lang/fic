//! Bindings: what every name in a body denotes, and the type of every
//! expression. Built once by the binding pass, read by later checks and by
//! the backends. Data only; immutable after the build; passed by `&`.
//!
//! The typing context holds what *declarations* mean; this holds what each
//! *use* means. Scopes nest system > program > (event | process), and an
//! event and a process never see each other's variables: a process value
//! reaches an event only as a carrier. A process scope holds its parameters
//! and its `x: T;` declarations; a receive binder `c?x` lives only in the
//! continuation of its prefix. Each process and event lists its variables
//! ([`ProcessBindings`], [`EventBindings`]), and each use is keyed by its
//! source span — types stay off the AST, as in rustc's `TypeckResults` or
//! Go's `types.Info`.
//!
//! No values live here. A compilation backend keeps its own valuation
//! (variable → machine value) per live scope, built from these lists; the
//! model backend has no values at all.

use std::collections::HashMap;
use std::ops::Range;

use crate::ast::{ConstDecl, EvtDecl, Expr, ProcessDecl, VarDecl};
use crate::ty::Ty;

/// What a name used in a body denotes.
#[derive(Debug, Clone, Copy)]
pub enum Binding<'s> {
    /// A program variable.
    Global(&'s VarDecl),
    /// A system constant.
    Const(&'s ConstDecl),
    /// A process parameter, by position.
    Param {
        /// The declaring process.
        process: &'s ProcessDecl,
        /// Index into its parameters.
        index: usize,
    },
    /// A process's `x: T;` declaration.
    Local {
        /// The declaring process.
        process: &'s ProcessDecl,
        /// The declaration.
        decl: &'s VarDecl,
    },
    /// A receive binder `c?x`.
    Recv {
        /// The process the receive is in.
        process: &'s ProcessDecl,
        /// Index into its [`ProcessBindings::binders`].
        index: usize,
    },
    /// An event carrier, by position.
    Carrier {
        /// The declaring event.
        event: &'s EvtDecl,
        /// Index into its carriers.
        index: usize,
    },
    /// An event's `T x;` declaration.
    EventLocal {
        /// The declaring event.
        event: &'s EvtDecl,
        /// The declaration.
        decl: &'s VarDecl,
    },
}

/// One receive binder `c?x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecvBinder<'s> {
    /// The bound name.
    pub name: &'s str,
    /// The channel received on.
    pub chan: &'s str,
    /// `Σ(c)`.
    pub ty: Ty,
    /// The span of the receive event.
    pub span: Range<usize>,
}

/// The variables of one process, in source order.
#[derive(Debug)]
pub struct ProcessBindings<'s> {
    /// The process.
    pub decl: &'s ProcessDecl,
    /// Parameter types, in the order of `decl.params`.
    pub params: Vec<Ty>,
    /// `x: T;` declarations with their types.
    pub locals: Vec<(&'s VarDecl, Ty)>,
    /// Receive binders.
    pub binders: Vec<RecvBinder<'s>>,
}

/// The local declarations of one event, in source order; its carriers'
/// types are its signature in the typing context.
#[derive(Debug)]
pub struct EventBindings<'s> {
    /// The event.
    pub decl: &'s EvtDecl,
    /// `T x;` declarations with their types.
    pub locals: Vec<(&'s VarDecl, Ty)>,
}

/// One program's bindings.
#[derive(Debug, Default)]
pub struct ProgramBindings<'s> {
    uses: HashMap<Range<usize>, Binding<'s>>,
    types: HashMap<Range<usize>, Ty>,
    args: HashMap<Range<usize>, Vec<Binding<'s>>>,
    processes: HashMap<&'s str, ProcessBindings<'s>>,
    process_order: Vec<&'s str>,
    events: HashMap<&'s str, EventBindings<'s>>,
    event_order: Vec<&'s str>,
}

impl<'s> ProgramBindings<'s> {
    /// What the variable or assignment target at `span` denotes.
    pub fn binding_at(&self, span: &Range<usize>) -> Option<&Binding<'s>> {
        self.uses.get(span)
    }

    /// The type of `expr`.
    pub fn ty_of(&self, expr: &Expr) -> Option<&Ty> {
        self.types.get(&expr.span)
    }

    /// The actuals of the process reference or event use at `span`.
    pub fn args_at(&self, span: &Range<usize>) -> Option<&[Binding<'s>]> {
        self.args.get(span).map(Vec::as_slice)
    }

    /// The variables of process `name`.
    pub fn process(&self, name: &str) -> Option<&ProcessBindings<'s>> {
        self.processes.get(name)
    }

    /// The locals of event `name`.
    pub fn event(&self, name: &str) -> Option<&EventBindings<'s>> {
        self.events.get(name)
    }

    /// Every process, in source order.
    pub fn processes(&self) -> impl Iterator<Item = &ProcessBindings<'s>> {
        self.process_order.iter().map(|name| &self.processes[name])
    }

    /// Every event, in source order.
    pub fn events(&self) -> impl Iterator<Item = &EventBindings<'s>> {
        self.event_order.iter().map(|name| &self.events[name])
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the binding pass fills these; it lands next")
)]
impl<'s> ProgramBindings<'s> {
    pub(crate) fn record_use(&mut self, span: Range<usize>, binding: Binding<'s>) {
        self.uses.insert(span, binding);
    }

    pub(crate) fn record_ty(&mut self, span: Range<usize>, ty: Ty) {
        self.types.insert(span, ty);
    }

    pub(crate) fn record_args(&mut self, span: Range<usize>, args: Vec<Binding<'s>>) {
        self.args.insert(span, args);
    }

    pub(crate) fn add_process(&mut self, process: ProcessBindings<'s>) {
        let name = process.decl.name.as_str();
        if self.processes.insert(name, process).is_none() {
            self.process_order.push(name);
        }
    }

    pub(crate) fn add_event(&mut self, event: EventBindings<'s>) {
        let name = event.decl.name.as_str();
        if self.events.insert(name, event).is_none() {
            self.event_order.push(name);
        }
    }
}

/// The whole project's bindings, one [`ProgramBindings`] per PD program.
#[derive(Debug, Default)]
pub struct Bindings<'s> {
    programs: HashMap<&'s str, ProgramBindings<'s>>,
}

impl<'s> Bindings<'s> {
    /// The bindings of the program implementing `pd`.
    pub fn program(&self, pd: &str) -> Option<&ProgramBindings<'s>> {
        self.programs.get(pd)
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the binding pass fills these; it lands next")
)]
impl<'s> Bindings<'s> {
    pub(crate) fn program_mut(&mut self, pd: &'s str) -> &mut ProgramBindings<'s> {
        self.programs.entry(pd).or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{ExprKind, Lit, PrimitiveType, Process, Statement};
    use crate::parser::parse_program;
    use std::ptr;

    const FI: &str = "
        evt show.|n: int|: count = n;
        evt tally: tmp: int; tmp = 1;
        proc Reply(pkt: int) { x: int; ball?y -> Skip; }
        proc Init() { Skip; }
    ";

    fn int() -> Ty {
        Ty::Prim(PrimitiveType::Int64)
    }

    #[test]
    fn a_program_answers_by_span_name_and_order() {
        let program = parse_program(FI).expect("parses");
        let reply = &program.processes[0];
        let init = &program.processes[1];
        let tally = &program.events[1];
        let Process::Seq(items) = &reply.body else {
            panic!("Reply's body is a sequence");
        };
        let Process::Decl(x) = &items[0] else {
            panic!("Reply declares x first");
        };
        let Statement::Decl(tmp) = &tally.body[0] else {
            panic!("tally declares tmp first");
        };

        let mut bindings = Bindings::default();
        let p = bindings.program_mut("p");
        p.add_process(ProcessBindings {
            decl: reply,
            params: vec![int()],
            locals: vec![(x, int())],
            binders: vec![RecvBinder {
                name: "y",
                chan: "ball",
                ty: Ty::Prim(PrimitiveType::Byte),
                span: 0..1,
            }],
        });
        p.add_process(ProcessBindings {
            decl: init,
            params: Vec::new(),
            locals: Vec::new(),
            binders: Vec::new(),
        });
        p.add_event(EventBindings {
            decl: tally,
            locals: vec![(tmp, int())],
        });
        let param = Binding::Param {
            process: reply,
            index: 0,
        };
        p.record_use(10..13, param);
        p.record_args(20..30, vec![param]);
        let lit = Expr {
            kind: ExprKind::Lit(Lit::Int(1)),
            span: 40..41,
        };
        p.record_ty(lit.span.clone(), int());

        let p = bindings.program("p").expect("recorded");
        let is_reply_param = |b: &Binding| matches!(b, Binding::Param { process, index: 0 } if ptr::eq(*process, reply));
        assert!(p.binding_at(&(10..13)).is_some_and(is_reply_param));
        assert!(p.binding_at(&(11..13)).is_none(), "keys are exact spans");
        assert!(matches!(p.args_at(&(20..30)), Some([arg]) if is_reply_param(arg)));
        assert_eq!(p.ty_of(&lit), Some(&int()));
        assert_eq!(p.process("Reply").map(|r| r.binders[0].chan), Some("ball"));
        assert_eq!(p.event("tally").map(|e| e.locals.len()), Some(1));
        let order: Vec<&str> = p.processes().map(|r| r.decl.name.as_str()).collect();
        assert_eq!(order, ["Reply", "Init"]);
        assert!(bindings.program("q").is_none());
    }
}
